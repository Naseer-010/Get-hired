//! Runtime wiring: instantiates Sources, Scorer, DossierResearcher,
//! MessageDrafter, FollowupGenerator, GmailClient/MockEmailSender, Hooks,
//! TelegramChannel, and Pipeline from [`AppConfig`].

use std::sync::Arc;

use anyhow::Result;

use get_hired_apply::{BrowserDriver, MockBrowserDriver, PlaywrightSidecar};
use get_hired_channels::TelegramChannel;
use get_hired_core::profile::UserProfile;
use get_hired_core::traits::{Channel, Source};
use get_hired_llm::build_provider;
use get_hired_llm::faux::FauxProvider;
use get_hired_llm::provider::LlmProvider;
use get_hired_outreach::{
    DossierResearcher, EmailSender, FollowupGenerator, GmailClient, MessageDrafter,
    MockEmailSender, OpportunityScorer, SelectionCoachHook,
};
use get_hired_pipeline::Pipeline;
use get_hired_plugin_api::{
    McpClientManager, PluginKind, PluginManifest, PluginRegistry, PLUGIN_API_VERSION,
};
use get_hired_sources::{
    AshbySource, FauxSource, GreenhouseSource, HnSource, LeverSource, RemotiveSource, RssSource,
    WorkableSource, YcSource, DEFAULT_YC_HIRING_URL,
};
use get_hired_store::repos::ProfileRepo;
use get_hired_store::Database;

use crate::config::AppConfig;

/// Build enabled discovery [`Source`] plugins from configuration (or [`FauxSource`] when `faux` is true).
pub fn build_sources(config: &AppConfig, faux: bool) -> Result<Vec<Arc<dyn Source>>> {
    if faux {
        return Ok(vec![Arc::new(FauxSource::new())]);
    }

    let mut sources: Vec<Arc<dyn Source>> = Vec::new();
    let sc = &config.sources;

    if sc.yc_enabled {
        sources.push(Arc::new(YcSource::with_endpoint(
            DEFAULT_YC_HIRING_URL,
            sc.yc_batches.clone(),
        )?));
    }
    if sc.remotive_enabled {
        sources.push(Arc::new(RemotiveSource::new()?));
    }
    if sc.hn_enabled {
        sources.push(Arc::new(HnSource::new()?));
    }
    if !sc.greenhouse_boards.is_empty() {
        sources.push(Arc::new(GreenhouseSource::new(
            sc.greenhouse_boards.clone(),
        )?));
    }
    if !sc.lever_companies.is_empty() {
        sources.push(Arc::new(LeverSource::new(sc.lever_companies.clone())?));
    }
    if !sc.ashby_boards.is_empty() {
        sources.push(Arc::new(AshbySource::new(sc.ashby_boards.clone())?));
    }
    if !sc.workable_accounts.is_empty() {
        sources.push(Arc::new(WorkableSource::new(sc.workable_accounts.clone())?));
    }
    if !sc.rss_feeds.is_empty() {
        sources.push(Arc::new(RssSource::new(sc.rss_feeds.clone())?));
    }

    Ok(sources)
}

/// Build the configured [`TelegramChannel`] if enabled and token is present.
pub fn build_telegram_channel(config: &AppConfig) -> Option<Arc<TelegramChannel>> {
    if !config.telegram.enabled {
        return None;
    }
    let token = config
        .telegram
        .bot_token
        .as_deref()
        .filter(|t| !t.trim().is_empty())?;
    Some(Arc::new(TelegramChannel::new(
        token,
        config.telegram.chat_id,
    )))
}

/// Build the [`EmailSender`] (live [`GmailClient`] if configured, otherwise [`MockEmailSender`] for dry-run/faux).
pub fn build_email_sender(config: &AppConfig, faux: bool) -> Result<Arc<dyn EmailSender>> {
    if !faux && config.gmail.enabled && config.gmail.refresh_token.is_some() {
        Ok(Arc::new(GmailClient::new(config.gmail.clone())?))
    } else if config.dry_run || faux {
        Ok(Arc::new(MockEmailSender::new()))
    } else {
        Ok(Arc::new(GmailClient::new(Default::default())?))
    }
}

/// Build the single-instance browser automation driver (`MockBrowserDriver` when `faux`, else [`PlaywrightSidecar`]).
pub fn build_browser_driver(config: &AppConfig, faux: bool) -> Arc<dyn BrowserDriver> {
    if faux {
        Arc::new(MockBrowserDriver::new())
    } else {
        Arc::new(PlaywrightSidecar::new(
            &config.apply.sidecar_script,
            config.apply.headless,
            config.apply.chrome_path.clone(),
        ))
    }
}

fn build_static_registry(config: &AppConfig, sources: &[Arc<dyn Source>]) -> PluginRegistry {
    let mut reg = PluginRegistry::new();
    for s in sources {
        reg.register_source(s.clone(), "Built-in opportunity discovery source");
    }
    reg.register_hook(
        Arc::new(SelectionCoachHook::new(UserProfile::new(
            "Candidate",
            "candidate@example.com",
        ))),
        "selection_coach",
        "Attaches EvidenceBank & skill-gap suggestions to scored opportunities and approval cards",
    );
    if config.telegram.enabled {
        reg.add_manifest(PluginManifest::builtin(
            "telegram",
            PluginKind::Channel,
            "Telegram Bot API channel (digests, interactive approval cards, screenshots, /pause)",
            false,
        ));
    }
    reg
}

/// Build a static [`PluginRegistry`] of configured manifests without spawning external MCP servers.
pub fn list_plugin_manifests(config: &AppConfig, sources: &[Arc<dyn Source>]) -> PluginRegistry {
    let mut reg = build_static_registry(config, sources);
    if config.mcp.enabled {
        for server in config.mcp.servers.iter().filter(|s| s.enabled) {
            let cmd = if server.args.is_empty() {
                server.command.clone()
            } else {
                format!("{} {}", server.command, server.args.join(" "))
            };
            reg.add_manifest(PluginManifest {
                name: server.name.clone(),
                version: PLUGIN_API_VERSION.to_string(),
                api_version: PLUGIN_API_VERSION.to_string(),
                kind: PluginKind::McpServer,
                description: format!("Configured MCP stdio server ({})", cmd),
                read_only: server.read_only,
                transport: "mcp-stdio".to_string(),
            });
        }
    }
    reg
}

/// Assemble [`PluginRegistry`] with compiled `Source`/`Hook`/`Channel` manifests plus external MCP tools.
pub async fn build_plugin_registry(
    config: &AppConfig,
    sources: &[Arc<dyn Source>],
    connect_mcp: bool,
) -> (PluginRegistry, Option<McpClientManager>) {
    let mut reg = build_static_registry(config, sources);

    let mgr = if connect_mcp && config.mcp.enabled && !config.mcp.servers.is_empty() {
        let client_mgr = McpClientManager::new();
        client_mgr.connect_all(&config.mcp.servers, &mut reg).await;
        Some(client_mgr)
    } else {
        None
    };

    (reg, mgr)
}

/// Construct a full [`Pipeline`] wired with SQLite, LLMs, sources, MCP tools, outreach/Gmail, apply browser driver, hooks, and Telegram channel.
pub async fn build_pipeline(
    config: &AppConfig,
    db: &Database,
    faux: bool,
    override_channel: Option<Arc<dyn Channel>>,
) -> Result<(Arc<Pipeline>, Option<Arc<TelegramChannel>>)> {
    let faux = faux || config.offline_demo();
    let mut effective_config = config.clone();
    effective_config.apply_cli_overrides(config.effective_dry_run(faux));
    let config = &effective_config;
    if !config.auto_approve_sources.is_empty() {
        tracing::warn!("auto_approve_sources is ignored: outbound actions require user approval");
    }
    let sources = build_sources(config, faux)?;
    let profile = ProfileRepo::load(db.pool()).await?;
    let hooks = Pipeline::default_hooks(profile.clone());

    let (registry, _mcp_mgr) = build_plugin_registry(config, &sources, !faux).await;
    let ro_tools = registry.read_only_tools();

    let (scorer_llm, researcher, drafting_llm) = if faux {
        let f = Arc::new(seeded_faux_for_pipeline());
        let res = DossierResearcher::offline(f.clone())?;
        (
            f.clone() as Arc<dyn LlmProvider>,
            res,
            f as Arc<dyn LlmProvider>,
        )
    } else {
        let mut scoring = config.scoring_llm.clone();
        if scoring.provider.eq_ignore_ascii_case("openrouter")
            && scoring.model.ends_with(":free")
            && scoring
                .base_url
                .as_deref()
                .is_none_or(|url| url.trim_end_matches('/') == "https://openrouter.ai/api/v1")
        {
            // Free reasoning routes may exhaust the default allowance before emitting JSON.
            scoring.max_tokens = scoring.max_tokens.max(4096.min(scoring.context_window / 4));
        }
        let scoring_llm = build_provider(&scoring)?;
        let research_llm = build_provider(&config.scoring_llm)?;
        let drafting_llm = build_provider(&config.drafting_llm)?;
        let res = DossierResearcher::new(research_llm)?.with_tools(ro_tools);
        (scoring_llm, res, drafting_llm)
    };

    let scorer = OpportunityScorer::new(scorer_llm);
    let style = if config.monitoring.learning_enabled {
        if let Some(p) = &profile {
            get_hired_store::repos::LearningRepo::draft_style(db.pool(), &p.id.to_string()).await?
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let drafter =
        MessageDrafter::new(drafting_llm.clone()).with_style_examples(if style.is_empty() {
            vec![]
        } else {
            vec![style]
        });
    let followup_gen = FollowupGenerator::new(drafting_llm.clone());
    let email_sender = build_email_sender(config, faux)?;

    let tg = if faux {
        None
    } else {
        build_telegram_channel(config)
    };
    let channel: Option<Arc<dyn Channel>> =
        override_channel.or_else(|| tg.as_ref().map(|t| t.clone() as Arc<dyn Channel>));

    let mut safety = config.safety.clone();
    safety.dry_run = config.dry_run;

    let sender_email = config
        .gmail
        .sender_email
        .clone()
        .or_else(|| profile.map(|p| p.email));

    let mut pipeline = Pipeline::new(
        db.clone(),
        sources,
        scorer,
        researcher,
        hooks,
        channel,
        config.dry_run,
    )
    .with_outreach(
        drafter,
        followup_gen,
        email_sender,
        sender_email,
        safety.clone(),
        config.auto_approve_sources.clone(),
    );

    if faux || config.apply.enabled {
        let driver = build_browser_driver(config, faux);
        pipeline = pipeline.with_apply(driver, drafting_llm, &config.apply.screenshots_dir);
    }

    pipeline.sync_pause_from_store().await?;
    Ok((
        Arc::new(
            pipeline
                .with_source_filters(config.sources.keywords.clone())
                .with_policy(safety, config.scoring.clone())
                .with_learning(config.monitoring.learning_enabled),
        ),
        tg,
    ))
}

fn seeded_faux_for_pipeline() -> FauxProvider {
    let faux = FauxProvider::new();
    faux.queue_responses(vec![
        serde_json::json!({
            "score": 0.93,
            "reasons": ["Strong Rust & tokio fit", "Remote friendly YC startup"],
            "matched_skills": ["Rust", "tokio"],
            "missing_skills": []
        })
        .to_string(),
        serde_json::json!({
            "score": 0.85,
            "reasons": ["Real-time distributed systems match"],
            "matched_skills": ["Rust", "PostgreSQL"],
            "missing_skills": []
        })
        .to_string(),
        serde_json::json!({
            "score": 0.22,
            "reasons": ["Non-engineering marketing role"],
            "matched_skills": [],
            "missing_skills": ["Marketing"]
        })
        .to_string(),
        serde_json::json!({
            "company_summary": "HyperionDB builds a low-latency distributed storage engine in Rust.",
            "founder_bios": ["Alex Rivera (CEO)"],
            "recent_news": ["YC W25 Launch"],
            "tech_stack": ["Rust", "tokio"],
            "hook": "Saw your YC W25 launch benchmark on distributed Rust storage",
            "contacts": [{"name": "Alex Rivera", "role": "CEO"}]
        })
        .to_string(),
        serde_json::json!({
            "company_summary": "PulseStream processes 10M+ events/day in Rust and PostgreSQL.",
            "founder_bios": ["Elena Vance (CTO)"],
            "recent_news": ["HN Who is Hiring thread"],
            "tech_stack": ["Rust", "PostgreSQL"],
            "hook": "Noticed PulseStream handles 10M+ events/day in Rust",
            "contacts": [{"name": "Elena Vance", "role": "CTO", "email": "elena@pulsestream.example"}]
        })
        .to_string(),
        serde_json::json!({
            "subject": "Rust pipeline scale at PulseStream",
            "body": "Hi Elena,\n\nNoticed PulseStream processes 10M+ events/day in Rust and PostgreSQL. I recently built distributed-cache in Rust with tokio and led a real-time 10M/day data pipeline that cut p99 latency by 60%.\n\nWould love to grab 15 minutes to chat about your backend challenges.\n\nBest,\nCandidate",
            "hook_used": "10M+ events/day in Rust",
            "evidence_ids": []
        })
        .to_string(),
        serde_json::json!({
            "verified": true,
            "issues": [],
            "revised_body": null
        })
        .to_string(),
    ]);
    faux
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_plugin_api::McpServerSpec;

    #[test]
    fn test_list_plugin_manifests_does_not_spawn_mcp_servers() {
        let mut config = AppConfig::default();
        config.telegram.enabled = true;
        config.mcp.enabled = true;
        config.mcp.servers.push(McpServerSpec {
            name: "broken-mcp".to_string(),
            command: "/nonexistent/mcp-binary-should-never-be-spawned".to_string(),
            args: vec!["--serve".to_string()],
            read_only: true,
            enabled: true,
            ..Default::default()
        });
        config.mcp.servers.push(McpServerSpec {
            name: "disabled-mcp".to_string(),
            command: "npx".to_string(),
            args: vec![],
            read_only: false,
            enabled: false,
            ..Default::default()
        });

        let sources = build_sources(&config, true).unwrap();
        let reg = list_plugin_manifests(&config, &sources);
        let manifests = reg.manifests();

        assert!(manifests
            .iter()
            .any(|m| m.kind == PluginKind::Source && m.name == "faux"));
        assert!(manifests
            .iter()
            .any(|m| m.kind == PluginKind::Hook && m.name == "selection_coach"));
        assert!(manifests
            .iter()
            .any(|m| m.kind == PluginKind::Channel && m.name == "telegram"));

        let mcp_manifests: Vec<&PluginManifest> = manifests
            .iter()
            .filter(|m| m.kind == PluginKind::McpServer)
            .collect();
        assert_eq!(mcp_manifests.len(), 1);
        assert_eq!(mcp_manifests[0].name, "broken-mcp");
        assert!(mcp_manifests[0].read_only);
        assert_eq!(mcp_manifests[0].transport, "mcp-stdio");
        assert_eq!(reg.stats().tools_total, 0);
    }
}
