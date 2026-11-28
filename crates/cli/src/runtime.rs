//! Runtime wiring: instantiates Sources, Scorer, DossierResearcher, Hooks,
//! TelegramChannel, and Pipeline from [`AppConfig`].

use std::sync::Arc;

use anyhow::Result;

use get_hired_channels::TelegramChannel;
use get_hired_core::traits::{Channel, Source};
use get_hired_llm::build_provider;
use get_hired_llm::faux::FauxProvider;
use get_hired_llm::provider::LlmProvider;
use get_hired_outreach::{DossierResearcher, OpportunityScorer};
use get_hired_pipeline::Pipeline;
use get_hired_sources::{
    AshbySource, FauxSource, GreenhouseSource, HnSource, LeverSource, RssSource, WorkableSource,
    YcSource, DEFAULT_YC_HIRING_URL,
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

/// Construct a full [`Pipeline`] wired with SQLite, LLMs, sources, hooks, and optional Telegram channel.
pub async fn build_pipeline(
    config: &AppConfig,
    db: &Database,
    faux: bool,
    override_channel: Option<Arc<dyn Channel>>,
) -> Result<(Arc<Pipeline>, Option<Arc<TelegramChannel>>)> {
    let sources = build_sources(config, faux)?;
    let profile = ProfileRepo::load(db.pool()).await?;
    let hooks = Pipeline::default_hooks(profile);

    let (scorer_llm, researcher) = if faux {
        let f = Arc::new(seeded_faux_for_pipeline());
        let res = DossierResearcher::offline(f.clone())?;
        (f as Arc<dyn LlmProvider>, res)
    } else {
        let scoring_llm = build_provider(&config.scoring_llm)?;
        let research_llm = build_provider(&config.scoring_llm)?;
        let res = DossierResearcher::new(research_llm)?;
        (scoring_llm, res)
    };

    let scorer = OpportunityScorer::new(scorer_llm);
    let tg = if faux {
        None
    } else {
        build_telegram_channel(config)
    };
    let channel: Option<Arc<dyn Channel>> = override_channel
        .or_else(|| tg.as_ref().map(|t| t.clone() as Arc<dyn Channel>));

    let pipeline = Arc::new(Pipeline::new(
        db.clone(),
        sources,
        scorer,
        researcher,
        hooks,
        channel,
        config.dry_run,
    ));

    Ok((pipeline, tg))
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
    ]);
    faux
}
