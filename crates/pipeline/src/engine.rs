//! Durable state-machine pipeline engine for Goal 2 (Discover -> Dedupe -> Score -> Research -> Digest).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use tracing::{error, info, instrument, warn};

use get_hired_channels::{format_digest_messages, DigestItem};
use get_hired_core::events::{EventKind, PipelineEvent};
use get_hired_core::profile::UserProfile;
use get_hired_core::traits::{Channel, Inbound, InboundKind, Outbound, OutboundKind, Source, SourceContext};
use get_hired_core::types::OpportunityStage;
use get_hired_outreach::{DossierResearcher, HookRegistry, OpportunityScorer, SelectionCoachHook};
use get_hired_store::repos::{
    AuditRepo, ContactRepo, DailyStatsRepo, DossierRepo, OpportunityRepo, PipelineStateRepo,
    ProfileRepo,
};
use get_hired_store::Database;

/// Options controlling a single pipeline pass.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub run_discover: bool,
    pub run_score: bool,
    pub run_research: bool,
    pub send_digest: bool,
    pub limit: usize,
    pub digest_limit: usize,
    pub filters: Vec<String>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            run_discover: true,
            run_score: true,
            run_research: true,
            send_digest: true,
            limit: 25,
            digest_limit: 10,
            filters: vec![],
        }
    }
}

/// Summary metrics produced by a pipeline run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PipelineReport {
    pub discovered: usize,
    pub deduped_skipped: usize,
    pub scored: usize,
    pub above_threshold: usize,
    pub below_threshold_skipped: usize,
    pub researched: usize,
    pub digest_items_sent: usize,
    pub errors: Vec<String>,
}

/// Orchestrates sources, scoring, dossier synthesis, hooks, and Telegram digest delivery.
pub struct Pipeline {
    db: Database,
    sources: Vec<Arc<dyn Source>>,
    scorer: OpportunityScorer,
    researcher: DossierResearcher,
    hooks: HookRegistry,
    channel: Option<Arc<dyn Channel>>,
    paused: Arc<AtomicBool>,
    dry_run: bool,
    max_retries: i32,
}

impl Pipeline {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db: Database,
        sources: Vec<Arc<dyn Source>>,
        scorer: OpportunityScorer,
        researcher: DossierResearcher,
        hooks: HookRegistry,
        channel: Option<Arc<dyn Channel>>,
        dry_run: bool,
    ) -> Self {
        Self {
            db,
            sources,
            scorer,
            researcher,
            hooks,
            channel,
            paused: Arc::new(AtomicBool::new(false)),
            dry_run,
            max_retries: 3,
        }
    }

    /// Build a [`HookRegistry`] pre-loaded with [`SelectionCoachHook`] when a profile exists.
    pub fn default_hooks(profile: Option<UserProfile>) -> HookRegistry {
        let mut reg = HookRegistry::new();
        if let Some(p) = profile {
            reg.register(Box::new(SelectionCoachHook::new(p)));
        }
        reg
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    pub fn paused_flag(&self) -> Arc<AtomicBool> {
        self.paused.clone()
    }

    /// Execute requested pipeline stages sequentially with SQLite state persistence.
    #[instrument(skip(self, opts))]
    pub async fn run_once(&self, opts: &RunOptions) -> anyhow::Result<PipelineReport> {
        let mut report = PipelineReport::default();

        if self.is_paused() {
            warn!("Pipeline is paused; skipping run_once");
            return Ok(report);
        }

        if opts.run_discover {
            self.stage_discover(opts, &mut report).await;
        }

        let profile = ProfileRepo::load(self.db.pool()).await?.unwrap_or_else(|| {
            warn!("No ingested user profile found; using empty fallback profile for scoring");
            UserProfile::new("Candidate", "candidate@example.com")
        });

        let mut coach_tips_by_opp: HashMap<String, Vec<String>> = HashMap::new();

        if opts.run_score {
            self.stage_score(&profile, opts, &mut coach_tips_by_opp, &mut report)
                .await;
        }

        if opts.run_research {
            self.stage_research(opts, &mut report).await;
        }

        if opts.send_digest {
            self.stage_digest(&profile, opts, &coach_tips_by_opp, &mut report)
                .await;
        }

        Ok(report)
    }

    async fn stage_discover(&self, opts: &RunOptions, report: &mut PipelineReport) {
        let ctx = SourceContext {
            last_fetch: None,
            max_results: opts.limit,
            filters: opts.filters.clone(),
        };

        for src in &self.sources {
            if self.is_paused() {
                break;
            }
            info!(source = src.name(), "Fetching opportunities");
            match src.fetch(&ctx).await {
                Ok(items) => {
                    for opp in items {
                        let cross_dup = OpportunityRepo::exists_by_company_and_title(
                            self.db.pool(),
                            &opp.company,
                            &opp.title,
                        )
                        .await
                        .unwrap_or(false);
                        if cross_dup {
                            report.deduped_skipped += 1;
                            continue;
                        }

                        match OpportunityRepo::insert(self.db.pool(), &opp).await {
                            Ok(true) => {
                                let opp_id = opp.id.to_string();
                                for c in &opp.contacts {
                                    let _ = ContactRepo::upsert(self.db.pool(), c).await;
                                    let _ = ContactRepo::link_to_opportunity(
                                        self.db.pool(),
                                        &opp_id,
                                        &c.id.to_string(),
                                    )
                                    .await;
                                }
                                let _ = PipelineStateRepo::mark_clean(
                                    self.db.pool(),
                                    &opp_id,
                                    OpportunityStage::Discovered.as_str(),
                                )
                                .await;
                                let _ = AuditRepo::log(
                                    self.db.pool(),
                                    "opportunity_discovered",
                                    Some(&opp_id),
                                    Some(&serde_json::json!({
                                        "company": opp.company,
                                        "title": opp.title,
                                        "source": opp.source.as_str(),
                                    })),
                                )
                                .await;
                                report.discovered += 1;
                            }
                            Ok(false) => {
                                report.deduped_skipped += 1;
                            }
                            Err(e) => {
                                report.errors.push(format!("Insert error: {}", e));
                            }
                        }
                    }
                }
                Err(e) => {
                    warn!(source = src.name(), error = %e, "Source fetch failed");
                    report
                        .errors
                        .push(format!("Source '{}' failed: {}", src.name(), e));
                }
            }
        }
    }

    async fn stage_score(
        &self,
        profile: &UserProfile,
        opts: &RunOptions,
        coach_tips_by_opp: &mut HashMap<String, Vec<String>>,
        report: &mut PipelineReport,
    ) {
        let rows = match OpportunityRepo::by_stage_limit(
            self.db.pool(),
            OpportunityStage::Discovered,
            opts.limit as i64,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                report.errors.push(format!("Load discovered error: {}", e));
                return;
            }
        };

        let threshold = profile.safety_limits.min_score_threshold;

        for row in rows {
            if self.is_paused() {
                break;
            }
            let opp = match OpportunityRepo::row_to_domain(&row) {
                Ok(o) => o,
                Err(e) => {
                    report.errors.push(format!("Decode error: {}", e));
                    continue;
                }
            };
            let opp_id = opp.id.to_string();

            if !is_retry_eligible(&self.db, &opp_id, self.max_retries).await {
                continue;
            }

            match self.scorer.score(&opp, profile).await {
                Ok(score_out) => {
                    report.scored += 1;
                    let next_stage = if score_out.score >= threshold {
                        report.above_threshold += 1;
                        OpportunityStage::Scored
                    } else {
                        report.below_threshold_skipped += 1;
                        OpportunityStage::Skipped
                    };

                    if let Err(e) = OpportunityRepo::update_score_and_stage(
                        self.db.pool(),
                        &opp_id,
                        score_out.score,
                        &score_out.reasons,
                        next_stage,
                    )
                    .await
                    {
                        report.errors.push(format!("Update score error: {}", e));
                        continue;
                    }

                    let _ = PipelineStateRepo::mark_clean(
                        self.db.pool(),
                        &opp_id,
                        next_stage.as_str(),
                    )
                    .await;

                    // Dispatch SelectionCoachHook / custom hooks on OpportunityScored
                    let ev = PipelineEvent::new(EventKind::OpportunityScored)
                        .with_opportunity(opp.id)
                        .with_data(serde_json::json!({
                            "title": opp.title,
                            "company": opp.company,
                            "source": opp.source.as_str(),
                            "score": score_out.score,
                            "matched_skills": score_out.matched_skills,
                            "missing_skills": score_out.missing_skills,
                        }));

                    let mut suggestions = Vec::new();
                    match self.hooks.dispatch(&ev) {
                        Ok(annotations) => {
                            for ann in annotations {
                                if let Some(arr) = ann.get("suggestions").and_then(|v| v.as_array()) {
                                    for item in arr.iter().filter_map(|x| x.as_str()) {
                                        suggestions.push(item.to_string());
                                    }
                                }
                            }
                        }
                        Err(veto) => {
                            let _ = OpportunityRepo::update_stage(
                                self.db.pool(),
                                &opp_id,
                                OpportunityStage::Skipped,
                            )
                            .await;
                            let _ = AuditRepo::log(
                                self.db.pool(),
                                "opportunity_vetoed",
                                Some(&opp_id),
                                Some(&serde_json::json!({"reason": veto})),
                            )
                            .await;
                            continue;
                        }
                    }

                    if !suggestions.is_empty() {
                        coach_tips_by_opp.insert(opp_id.clone(), suggestions.clone());
                    }

                    let _ = AuditRepo::log(
                        self.db.pool(),
                        "opportunity_scored",
                        Some(&opp_id),
                        Some(&serde_json::json!({
                            "score": score_out.score,
                            "reasons": score_out.reasons,
                            "coach_tips": suggestions,
                        })),
                    )
                    .await;
                }
                Err(e) => {
                    record_retry_failure(
                        &self.db,
                        &opp_id,
                        OpportunityStage::Discovered.as_str(),
                        &e.to_string(),
                    )
                    .await;
                    report
                        .errors
                        .push(format!("Score failed for {}: {}", opp.company, e));
                }
            }
        }
    }

    async fn stage_research(&self, opts: &RunOptions, report: &mut PipelineReport) {
        let rows = match OpportunityRepo::by_stage_limit(
            self.db.pool(),
            OpportunityStage::Scored,
            opts.limit as i64,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                report.errors.push(format!("Load scored error: {}", e));
                return;
            }
        };

        for row in rows {
            if self.is_paused() {
                break;
            }
            let opp = match OpportunityRepo::row_to_domain(&row) {
                Ok(o) => o,
                Err(e) => {
                    report.errors.push(format!("Decode error: {}", e));
                    continue;
                }
            };
            let opp_id = opp.id.to_string();

            if !is_retry_eligible(&self.db, &opp_id, self.max_retries).await {
                continue;
            }

            match self.researcher.research(&opp).await {
                Ok(res) => {
                    if let Err(e) = DossierRepo::save(self.db.pool(), &res.dossier).await {
                        report.errors.push(format!("Save dossier error: {}", e));
                        continue;
                    }
                    for c in &res.contacts {
                        let _ = ContactRepo::upsert(self.db.pool(), c).await;
                        let _ = ContactRepo::link_to_opportunity(
                            self.db.pool(),
                            &opp_id,
                            &c.id.to_string(),
                        )
                        .await;
                    }
                    let _ = OpportunityRepo::update_stage(
                        self.db.pool(),
                        &opp_id,
                        OpportunityStage::Researched,
                    )
                    .await;
                    let _ = PipelineStateRepo::mark_clean(
                        self.db.pool(),
                        &opp_id,
                        OpportunityStage::Researched.as_str(),
                    )
                    .await;
                    let _ = AuditRepo::log(
                        self.db.pool(),
                        "opportunity_researched",
                        Some(&opp_id),
                        Some(&serde_json::json!({
                            "hook": res.dossier.hook,
                            "contacts_found": res.contacts.len(),
                        })),
                    )
                    .await;
                    report.researched += 1;
                }
                Err(e) => {
                    record_retry_failure(
                        &self.db,
                        &opp_id,
                        OpportunityStage::Scored.as_str(),
                        &e.to_string(),
                    )
                    .await;
                    report
                        .errors
                        .push(format!("Research failed for {}: {}", opp.company, e));
                }
            }
        }
    }

    async fn stage_digest(
        &self,
        profile: &UserProfile,
        opts: &RunOptions,
        coach_tips_by_opp: &HashMap<String, Vec<String>>,
        report: &mut PipelineReport,
    ) {
        let Some(ref channel) = self.channel else {
            return;
        };

        let items = match self
            .build_digest_items(
                profile.safety_limits.min_score_threshold,
                opts.digest_limit as i64,
                coach_tips_by_opp,
            )
            .await
        {
            Ok(v) => v,
            Err(e) => {
                report.errors.push(format!("Build digest error: {}", e));
                return;
            }
        };

        let item_count = items.len();
        let messages = format_digest_messages(&items, self.dry_run);
        for msg in messages {
            if let Err(e) = channel.send(msg).await {
                error!(error = %e, "Failed to deliver Telegram digest");
                report.errors.push(format!("Digest send error: {}", e));
                return;
            }
        }

        report.digest_items_sent = item_count;
        let _ = DailyStatsRepo::increment_today(self.db.pool(), "digests_sent", 1).await;
        let _ = AuditRepo::log(
            self.db.pool(),
            "digest_sent",
            None,
            Some(&serde_json::json!({"items": item_count, "dry_run": self.dry_run})),
        )
        .await;
    }

    /// Build [`DigestItem`]s from persisted SQLite opportunities, dossiers, contacts, and hooks.
    pub async fn build_digest_items(
        &self,
        min_score: f64,
        limit: i64,
        cached_tips: &HashMap<String, Vec<String>>,
    ) -> anyhow::Result<Vec<DigestItem>> {
        let rows = OpportunityRepo::top_for_digest(self.db.pool(), min_score, limit).await?;
        let mut items = Vec::with_capacity(rows.len());

        for row in rows {
            let opp = OpportunityRepo::row_to_domain(&row)?;
            let opp_id = opp.id.to_string();
            let dossier = DossierRepo::get_by_opportunity(self.db.pool(), &opp_id).await?;
            let contacts = ContactRepo::for_opportunity(self.db.pool(), &opp_id).await?;

            let coach_tips = if let Some(tips) = cached_tips.get(&opp_id) {
                tips.clone()
            } else {
                let ev = PipelineEvent::new(EventKind::OpportunityScored)
                    .with_opportunity(opp.id)
                    .with_data(serde_json::json!({
                        "title": opp.title,
                        "company": opp.company,
                        "source": opp.source.as_str(),
                        "score": opp.score,
                    }));
                self.hooks
                    .dispatch(&ev)
                    .unwrap_or_default()
                    .into_iter()
                    .flat_map(|v| {
                        v.get("suggestions")
                            .and_then(|s| s.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|x| x.as_str().map(str::to_string))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default()
                    })
                    .collect()
            };

            items.push(DigestItem {
                opportunity: opp,
                dossier,
                contacts,
                coach_tips,
            });
        }

        Ok(items)
    }

    /// Handle inbound control messages arriving from Telegram or TUI.
    pub async fn handle_inbound(&self, inbound: Inbound) {
        match inbound.kind {
            InboundKind::Pause => {
                self.set_paused(true);
                let _ = AuditRepo::log(self.db.pool(), "pipeline_paused", None, None).await;
                self.reply_status("Pipeline PAUSED. Send /resume to continue.")
                    .await;
            }
            InboundKind::Resume => {
                self.set_paused(false);
                let _ = AuditRepo::log(self.db.pool(), "pipeline_resumed", None, None).await;
                self.reply_status("Pipeline RESUMED.").await;
            }
            InboundKind::Command(ref cmd) if cmd == "status" => {
                let counts = OpportunityRepo::count_by_stage(self.db.pool())
                    .await
                    .unwrap_or_default();
                let summary = if counts.is_empty() {
                    "No opportunities yet.".to_string()
                } else {
                    counts
                        .into_iter()
                        .map(|(s, c)| format!("{}: {}", s, c))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                self.reply_status(&format!(
                    "<b>Status</b> (paused={}, dry_run={})\n{}",
                    self.is_paused(),
                    self.dry_run,
                    summary
                ))
                .await;
            }
            InboundKind::Command(ref cmd) if cmd == "digest" => {
                let profile = ProfileRepo::load(self.db.pool())
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| UserProfile::new("Candidate", "candidate@example.com"));
                let opts = RunOptions {
                    run_discover: false,
                    run_score: false,
                    run_research: false,
                    send_digest: true,
                    ..Default::default()
                };
                let mut report = PipelineReport::default();
                self.stage_digest(&profile, &opts, &HashMap::new(), &mut report)
                    .await;
            }
            InboundKind::Command(ref cmd) if cmd == "run" => {
                if let Err(e) = self.run_once(&RunOptions::default()).await {
                    self.reply_status(&format!("Pipeline run failed: {}", e))
                        .await;
                }
            }
            _ => {}
        }
    }

    async fn reply_status(&self, text: &str) {
        if let Some(ref ch) = self.channel {
            let _ = ch
                .send(Outbound {
                    kind: OutboundKind::StatusUpdate,
                    text: text.to_string(),
                    buttons: vec![],
                    metadata: None,
                })
                .await;
        }
    }
}

async fn is_retry_eligible(db: &Database, opp_id: &str, max_retries: i32) -> bool {
    match PipelineStateRepo::get(db.pool(), opp_id).await {
        Ok(Some(state)) => {
            if state.retry_count >= max_retries {
                return false;
            }
            if let Some(ref next_at) = state.next_retry_at {
                if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(next_at) {
                    return dt.with_timezone(&Utc) <= Utc::now();
                }
            }
            true
        }
        _ => true,
    }
}

async fn record_retry_failure(db: &Database, opp_id: &str, stage: &str, err: &str) {
    let prev = PipelineStateRepo::get(db.pool(), opp_id)
        .await
        .ok()
        .flatten()
        .map(|s| s.retry_count)
        .unwrap_or(0);
    let next_count = prev + 1;
    let backoff_secs = 60i64 * (1i64 << next_count.min(6));
    let next_at = (Utc::now() + Duration::seconds(backoff_secs)).to_rfc3339();
    let _ = PipelineStateRepo::upsert(
        db.pool(),
        opp_id,
        stage,
        next_count,
        Some(err),
        Some(&next_at),
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_channels::MockChannel;
    use get_hired_core::profile::Project;
    use get_hired_llm::faux::FauxProvider;
    use get_hired_sources::FauxSource;

    #[tokio::test]
    async fn test_end_to_end_goal2_pipeline_with_faux_and_mock_channel() {
        let db = Database::in_memory().await.unwrap();

        let mut profile = UserProfile::new("Ada", "ada@example.com");
        profile.skills = vec!["Rust".to_string(), "tokio".to_string()];
        profile.safety_limits.min_score_threshold = 0.7;
        profile.projects.push(Project {
            name: "distributed-cache".to_string(),
            description: Some("Rust cache".to_string()),
            url: None,
            repo: None,
            tech_stack: vec!["Rust".to_string()],
            highlights: vec![],
        });
        profile.build_evidence_bank();
        ProfileRepo::save(db.pool(), &profile).await.unwrap();

        let llm = Arc::new(FauxProvider::new());
        // FauxSource yields 3 opps (HyperionDB, PulseStream, RetailCorp).
        // Queue 3 scoring responses, then 2 dossier responses for the 2 above-threshold opps.
        llm.queue_responses(vec![
            serde_json::json!({
                "score": 0.93,
                "reasons": ["Exact Rust + tokio match"],
                "matched_skills": ["Rust", "tokio"],
                "missing_skills": []
            })
            .to_string(),
            serde_json::json!({
                "score": 0.86,
                "reasons": ["Strong distributed systems fit"],
                "matched_skills": ["Rust"],
                "missing_skills": ["Kafka"]
            })
            .to_string(),
            serde_json::json!({
                "score": 0.20,
                "reasons": ["Non-engineering marketing role"],
                "matched_skills": [],
                "missing_skills": ["Marketing"]
            })
            .to_string(),
            serde_json::json!({
                "company_summary": "HyperionDB builds Rust storage.",
                "tech_stack": ["Rust", "tokio"],
                "hook": "Saw your W25 storage launch",
                "contacts": [{"name": "Sam Founder", "role": "CEO"}]
            })
            .to_string(),
            serde_json::json!({
                "company_summary": "PulseStream handles 10M events/day.",
                "tech_stack": ["Rust", "PostgreSQL"],
                "hook": "Impressive throughput benchmarks",
                "contacts": []
            })
            .to_string(),
        ]);

        let sources: Vec<Arc<dyn Source>> = vec![Arc::new(FauxSource::new())];
        let scorer = OpportunityScorer::new(llm.clone());
        let researcher = DossierResearcher::offline(llm.clone()).unwrap();
        let hooks = Pipeline::default_hooks(Some(profile.clone()));
        let mock_ch = Arc::new(MockChannel::new());

        let pipeline = Pipeline::new(
            db.clone(),
            sources,
            scorer,
            researcher,
            hooks,
            Some(mock_ch.clone()),
            true,
        );

        let report = pipeline.run_once(&RunOptions::default()).await.unwrap();
        assert_eq!(report.discovered, 3);
        assert_eq!(report.scored, 3);
        assert_eq!(report.above_threshold, 2);
        assert_eq!(report.below_threshold_skipped, 1);
        assert_eq!(report.researched, 2);
        assert_eq!(report.digest_items_sent, 2);

        let sent = mock_ch.sent_messages();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].text.contains("HyperionDB"));
        assert!(sent[0].text.contains("PulseStream"));
        assert!(!sent[0].text.contains("RetailCorp")); // skipped below threshold
        assert!(sent[0].text.contains("Saw your W25 storage launch"));

        // Second run should dedupe all 3 opportunities and discover 0 new ones
        let report2 = pipeline.run_once(&RunOptions::default()).await.unwrap();
        assert_eq!(report2.discovered, 0);
        assert_eq!(report2.deduped_skipped, 3);

        // Test /pause kill switch via handle_inbound
        pipeline
            .handle_inbound(Inbound {
                kind: InboundKind::Pause,
                data: Some("/pause".to_string()),
                from: "telegram:1".to_string(),
            })
            .await;
        assert!(pipeline.is_paused());

        db.close().await;
    }
}
