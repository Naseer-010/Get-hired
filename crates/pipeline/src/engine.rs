//! Durable state-machine pipeline engine for Discovery, Scoring, Dossier Research,
//! Drafting + Verification, Approval Gate, Gmail Sending, Reply Tracking, Follow-ups,
//! and Headless ATS Job Applications (Greenhouse, Lever, Ashby, Workable).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};
use tracing::{error, info, instrument, warn};

use get_hired_apply::{
    apply_form_url, select_adapter, submit_application, BrowserDriver, SubmitRequest,
};
use get_hired_channels::{
    format_application_approval_card, format_captcha_alert, format_digest_with_status,
    format_draft_approval_card, format_question_prompt, format_reply_alert, DigestItem,
    OutreachStatusSummary,
};
use get_hired_core::approval::{ApprovalDecision, ApprovalGate};
use get_hired_core::events::{EventKind, PipelineEvent};
use get_hired_core::profile::UserProfile;
use get_hired_core::traits::{
    Channel, Inbound, InboundKind, Outbound, OutboundKind, Source, SourceContext,
};
use get_hired_core::types::{
    Application, ApplicationStatus, Contact, Draft, DraftStatus, Id, MessageChannel, Opportunity,
    OpportunityStage, SafetyLimits,
};
use get_hired_llm::provider::LlmProvider;
use get_hired_outreach::{
    DossierResearcher, EmailPayload, EmailSender, FollowupGenerator, HookRegistry, MessageDrafter,
    OpportunityScorer, SelectionCoachHook,
};
use get_hired_store::repos::{
    AnswerBankRepo, ApplicationRepo, ApplicationReview, AuditRepo, ContactRepo, DailyStatsRepo,
    DossierRepo, DraftRepo, DraftReview, FollowupRepo, OpportunityRepo, PipelineStateRepo,
    ProfileRepo, SentMessageRepo,
};
use get_hired_store::Database;

/// Options controlling a single pipeline pass.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub run_discover: bool,
    pub run_score: bool,
    pub run_research: bool,
    pub run_draft: bool,
    pub run_apply: bool,
    pub run_track: bool,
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
            run_draft: false,
            run_apply: false,
            run_track: false,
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
    pub drafts_generated: usize,
    pub auto_sent: usize,
    pub applications_filled: usize,
    pub applications_submitted: usize,
    pub captchas_paused: usize,
    pub questions_asked: usize,
    pub replies_detected: usize,
    pub followups_prepared: usize,
    pub digest_items_sent: usize,
    pub errors: Vec<String>,
}

/// Orchestrates discovery, scoring, dossier synthesis, drafting, browser ATS filling,
/// type-safe approval gates, Gmail delivery, reply tracking, and Telegram notifications.
pub struct Pipeline {
    db: Database,
    sources: Vec<Arc<dyn Source>>,
    scorer: OpportunityScorer,
    researcher: DossierResearcher,
    drafter: Option<MessageDrafter>,
    followup_gen: Option<FollowupGenerator>,
    email_sender: Option<Arc<dyn EmailSender>>,
    sender_email: Option<String>,
    browser_driver: Option<Arc<dyn BrowserDriver>>,
    apply_llm: Option<Arc<dyn LlmProvider>>,
    screenshot_dir: String,
    hooks: HookRegistry,
    channel: Option<Arc<dyn Channel>>,
    approval_gate: Arc<RwLock<ApprovalGate>>,
    safety: SafetyLimits,
    auto_approve_sources: HashSet<String>,
    paused: Arc<AtomicBool>,
    dry_run: bool,
    max_retries: i32,
    learning_enabled: bool,
    run_lock: Mutex<()>,
    action_lock: Mutex<()>,
    pause_lock: Mutex<()>,
    configured_rubric: Option<get_hired_core::types::ScoringRubric>,
    source_filters: Vec<String>,
    stopping: tokio::sync::watch::Sender<bool>,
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
            drafter: None,
            followup_gen: None,
            email_sender: None,
            sender_email: None,
            browser_driver: None,
            apply_llm: None,
            screenshot_dir: "screenshots".to_string(),
            hooks,
            channel,
            approval_gate: Arc::new(RwLock::new(ApprovalGate::new(dry_run))),
            safety: SafetyLimits {
                dry_run,
                ..Default::default()
            },
            auto_approve_sources: HashSet::new(),
            paused: Arc::new(AtomicBool::new(false)),
            dry_run,
            learning_enabled: true,
            max_retries: 3,
            run_lock: Mutex::new(()),
            action_lock: Mutex::new(()),
            pause_lock: Mutex::new(()),
            configured_rubric: None,
            source_filters: vec![],
            stopping: tokio::sync::watch::channel(false).0,
        }
    }

    /// Attach Goal 3 outreach capabilities (drafter, follow-up generator, email sender, safety caps).
    pub fn with_outreach(
        mut self,
        drafter: MessageDrafter,
        followup_gen: FollowupGenerator,
        email_sender: Arc<dyn EmailSender>,
        sender_email: Option<String>,
        safety: SafetyLimits,
        _auto_approve_sources: Vec<String>,
    ) -> Self {
        let gate = ApprovalGate::new(self.dry_run);
        self.drafter = Some(drafter);
        self.followup_gen = Some(followup_gen);
        self.email_sender = Some(email_sender);
        self.sender_email = sender_email;
        self.safety = safety;
        self.auto_approve_sources = HashSet::new();
        self.approval_gate = Arc::new(RwLock::new(gate));
        self
    }

    /// Attach Goal 4 ATS form-filling & submission capabilities.
    pub fn with_apply(
        mut self,
        browser_driver: Arc<dyn BrowserDriver>,
        apply_llm: Arc<dyn LlmProvider>,
        screenshot_dir: impl Into<String>,
    ) -> Self {
        self.browser_driver = Some(browser_driver);
        self.apply_llm = Some(apply_llm);
        self.screenshot_dir = screenshot_dir.into();
        self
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

    pub fn with_learning(mut self, enabled: bool) -> Self {
        self.learning_enabled = enabled;
        self
    }

    pub fn with_source_filters(mut self, filters: Vec<String>) -> Self {
        self.source_filters = filters;
        self
    }

    /// Configuration policy is authoritative; profile preferences remain user evidence.
    pub fn with_policy(
        mut self,
        safety: SafetyLimits,
        rubric: get_hired_core::types::ScoringRubric,
    ) -> Self {
        self.safety = safety;
        self.configured_rubric = Some(rubric);
        self
    }

    async fn record_choice(
        &self,
        subject: &str,
        opp: &str,
        choice: &str,
        details: Option<&str>,
    ) -> anyhow::Result<()> {
        if self.learning_enabled {
            if let Some(profile) = ProfileRepo::load(self.db.pool()).await? {
                get_hired_store::repos::LearningRepo::record(
                    self.db.pool(),
                    &profile.id.to_string(),
                    subject,
                    opp,
                    choice,
                    details,
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn apply_paused_state(&self, paused: bool) {
        let mut gate = self.approval_gate.write().await;
        let paused = paused || *self.stopping.borrow();
        self.paused.store(paused, Ordering::SeqCst);
        gate.set_paused(paused);
    }

    pub async fn set_paused(&self, paused: bool) {
        let _guard = self.pause_lock.lock().await;
        if let Err(error) = get_hired_store::repos::LearningRepo::set_state(
            self.db.pool(),
            "service:paused",
            if paused { "true" } else { "false" },
        )
        .await
        {
            error!(%error, "Could not persist pause state");
        }
        self.apply_paused_state(paused).await;
    }

    /// Observe durable console state without writing an older observed value back to SQLite.
    pub async fn sync_pause_from_store(&self) -> anyhow::Result<()> {
        let _guard = self.pause_lock.lock().await;
        let paused = get_hired_store::repos::LearningRepo::state(self.db.pool(), "service:paused")
            .await?
            .as_deref()
            == Some("true");
        self.apply_paused_state(paused).await;
        Ok(())
    }

    pub fn paused_flag(&self) -> Arc<AtomicBool> {
        self.paused.clone()
    }

    /// Execute requested pipeline stages sequentially with SQLite state persistence.
    #[instrument(skip(self, opts))]
    pub async fn run_once(&self, opts: &RunOptions) -> anyhow::Result<PipelineReport> {
        let mut cancelled = self.stopping.subscribe();
        anyhow::ensure!(!*cancelled.borrow(), "Pipeline is reloading");
        tokio::select! {
            result = self.run_once_inner(opts) => result,
            _ = cancelled.changed() => anyhow::bail!("Pipeline work stopped for configuration reload"),
        }
    }

    /// Stop old scheduled work and wait for approved external actions before reconfiguration.
    /// This deliberately does not change the user's durable pause setting.
    pub async fn quiesce(&self) {
        self.stopping.send_replace(true);
        self.apply_paused_state(true).await;
        let _run = self.run_lock.lock().await;
        let _action = self.action_lock.lock().await;
        if let Some(driver) = &self.browser_driver {
            if let Err(error) = driver.close().await {
                warn!(%error, "Browser shutdown during reload failed");
            }
        }
    }

    async fn run_once_inner(&self, opts: &RunOptions) -> anyhow::Result<PipelineReport> {
        let _run = self.run_lock.lock().await;
        let mut report = PipelineReport::default();

        if self.is_paused() {
            warn!("Pipeline is paused; skipping run_once");
            return Ok(report);
        }

        if opts.run_discover {
            self.stage_discover(opts, &mut report).await;
        }

        let stored_profile = ProfileRepo::load(self.db.pool()).await?;
        anyhow::ensure!(
            stored_profile.is_some() || !(opts.run_apply || opts.run_draft || opts.run_score),
            "Ingest a real profile before scoring, drafting, or filling applications"
        );
        let mut profile = stored_profile.unwrap_or_else(|| {
            warn!("No ingested user profile found; using empty fallback profile");
            UserProfile::new("Candidate", "candidate@example.com")
        });

        profile.safety_limits = self.safety.clone();
        if let Some(rubric) = &self.configured_rubric {
            profile.rubric = rubric.clone();
        }
        // Monitoring stores independently collected evidence in the same bank.
        profile.evidence_bank =
            get_hired_store::repos::EvidenceRepo::load_bank(self.db.pool()).await?;
        let mut coach_tips_by_opp: HashMap<String, Vec<String>> = HashMap::new();

        if opts.run_score {
            self.stage_score(&profile, opts, &mut coach_tips_by_opp, &mut report)
                .await;
        }

        if opts.run_research {
            self.stage_research(opts, &mut report).await;
        }

        if opts.run_draft {
            self.stage_draft(&profile, opts, &mut report).await;
        }

        if opts.run_apply {
            self.stage_apply(&profile, opts, &mut report).await;
        }

        if opts.run_track {
            self.stage_track_and_followup(&profile, &mut report).await;
        }

        self.deliver_pending_reviews(&profile, &mut report).await;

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
            filters: self
                .source_filters
                .iter()
                .chain(&opts.filters)
                .cloned()
                .collect(),
        };

        for src in &self.sources {
            if self.is_paused() {
                break;
            }
            info!(source = src.name(), "Fetching opportunities");
            let key = format!("source_checkpoint:{}", src.name());
            let mut source_ctx = ctx.clone();
            source_ctx.last_fetch =
                get_hired_store::repos::LearningRepo::state(self.db.pool(), &key)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok())
                    .map(|t| t.with_timezone(&Utc));
            if src.name() == "remotive"
                && source_ctx
                    .last_fetch
                    .is_some_and(|t| Utc::now() - t < Duration::hours(6))
            {
                continue;
            }
            match src.fetch(&source_ctx).await {
                Ok(items) => {
                    for opp in items {
                        match OpportunityRepo::observe(self.db.pool(), &opp).await {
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
                    let _ = get_hired_store::repos::LearningRepo::set_state(
                        self.db.pool(),
                        &key,
                        &Utc::now().to_rfc3339(),
                    )
                    .await;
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
        let rows = match OpportunityRepo::ready_by_stage_limit(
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
                Ok(mut score_out) => {
                    let mut learning_opportunity = opp.clone();
                    learning_opportunity
                        .tags
                        .retain(|tag| !tag.starts_with("skill:"));
                    learning_opportunity.tags.extend(
                        score_out
                            .matched_skills
                            .iter()
                            .map(|s| format!("skill:{}", s.trim().to_lowercase())),
                    );
                    if self.learning_enabled
                        && !profile
                            .preferences
                            .excluded_companies
                            .iter()
                            .any(|c| c.eq_ignore_ascii_case(&opp.company))
                    {
                        match get_hired_store::repos::LearningRepo::opportunity_adjustment(
                            self.db.pool(),
                            &profile.id.to_string(),
                            &learning_opportunity,
                        )
                        .await
                        {
                            Ok(delta) if delta != 0.0 => {
                                score_out.score = (score_out.score + delta).clamp(0.0, 1.0);
                                score_out
                                    .reasons
                                    .push(format!("Learned preference adjustment: {delta:+.2}"));
                            }
                            Ok(_) => {}
                            Err(e) => report.errors.push(format!("Feedback lookup failed: {e}")),
                        }
                    }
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
                        if next_stage == OpportunityStage::Skipped {
                            "below_threshold"
                        } else {
                            next_stage.as_str()
                        },
                    )
                    .await;

                    if let Err(error) = OpportunityRepo::update_skill_tags(
                        self.db.pool(),
                        &opp_id,
                        &opp.tags,
                        &score_out.matched_skills,
                    )
                    .await
                    {
                        report
                            .errors
                            .push(format!("Save skill learning features: {error}"));
                    }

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

                    let suggestions = match self.dispatch_coach_tips(&ev) {
                        Ok(tips) => tips,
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
                    };

                    if !suggestions.is_empty() {
                        coach_tips_by_opp.insert(opp_id.clone(), suggestions.clone());
                    }

                    if score_out.score >= threshold {
                        let tip = suggestions.first().cloned().unwrap_or_else(|| {
                            "Review this opportunity against your current career goals.".into()
                        });
                        let _ = get_hired_store::repos::LearningRepo::suggest(
                            self.db.pool(),
                            &profile.id.to_string(),
                            &format!("match:{opp_id}"),
                            &format!(
                                "New match: {} at {} ({:.0}%). {}",
                                opp.title,
                                opp.company,
                                score_out.score * 100.0,
                                tip
                            ),
                        )
                        .await;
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
        let rows = match OpportunityRepo::ready_by_stage_limit(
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

    /// Generate evidence-grounded drafts for `Researched` opportunities with contacts,
    /// then dispatch Telegram approval cards (or auto-send for opted-in sources).
    async fn stage_draft(
        &self,
        profile: &UserProfile,
        opts: &RunOptions,
        report: &mut PipelineReport,
    ) {
        let Some(ref drafter) = self.drafter else {
            return;
        };
        let style = if self.learning_enabled {
            get_hired_store::repos::LearningRepo::draft_style(
                self.db.pool(),
                &profile.id.to_string(),
            )
            .await
            .unwrap_or_default()
        } else {
            String::new()
        };
        let drafter = drafter.clone().with_style_examples(if style.is_empty() {
            vec![]
        } else {
            vec![style]
        });

        let rows = match OpportunityRepo::workflow_candidates(
            self.db.pool(),
            self.safety.min_score_threshold,
            opts.limit as i64,
            true,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                report.errors.push(format!("Load researched error: {}", e));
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

            if let Ok(existing) = DraftRepo::for_opportunity(self.db.pool(), &opp_id).await {
                if !existing.is_empty() {
                    continue;
                }
            }
            if !is_retry_eligible(&self.db, &opp_id, self.max_retries).await {
                continue;
            }

            let contacts = ContactRepo::for_opportunity(self.db.pool(), &opp_id)
                .await
                .unwrap_or_default();
            let Some((contact, channel)) = select_contact_and_channel(&self.db, &contacts).await
            else {
                continue;
            };

            let dossier = DossierRepo::get_by_opportunity(self.db.pool(), &opp_id)
                .await
                .ok()
                .flatten();

            match drafter
                .draft_and_verify(&opp, dossier.as_ref(), &contact, profile, channel)
                .await
            {
                Ok(draft_res) => {
                    let draft = draft_res.draft;
                    if let Err(e) = DraftRepo::insert(self.db.pool(), &draft).await {
                        report.errors.push(format!("Save draft error: {}", e));
                        continue;
                    }
                    let _ = OpportunityRepo::update_stage(
                        self.db.pool(),
                        &opp_id,
                        OpportunityStage::PendingApproval,
                    )
                    .await;
                    let _ = PipelineStateRepo::mark_clean(
                        self.db.pool(),
                        &opp_id,
                        OpportunityStage::PendingApproval.as_str(),
                    )
                    .await;

                    let ev = PipelineEvent::new(EventKind::DraftGenerated)
                        .with_opportunity(opp.id)
                        .with_data(serde_json::json!({
                            "title": opp.title,
                            "company": opp.company,
                            "source": opp.source.as_str(),
                            "channel": channel.as_str(),
                            "draft_id": draft.id.to_string(),
                        }));
                    let coach_tips = self.dispatch_coach_tips(&ev).unwrap_or_default();

                    let _ = AuditRepo::log(
                        self.db.pool(),
                        "draft_generated",
                        Some(&opp_id),
                        Some(&serde_json::json!({
                            "draft_id": draft.id.to_string(),
                            "channel": channel.as_str(),
                            "verification_notes": draft_res.verification_notes,
                        })),
                    )
                    .await;
                    report.drafts_generated += 1;

                    let src_key = opp.source.as_str();
                    if self.auto_approve_sources.contains(&src_key)
                        && !self.dry_run
                        && channel == MessageChannel::Email
                    {
                        match self
                            .execute_approved_draft(
                                &draft,
                                &opp,
                                &contact,
                                profile,
                                ApprovalDecision::AutoOptIn { source: src_key },
                            )
                            .await
                        {
                            Ok(()) => report.auto_sent += 1,
                            Err(e) => report.errors.push(format!("Auto-send error: {}", e)),
                        }
                    } else if self.channel.is_some() {
                        let evidence_claims = lookup_evidence_claims(profile, &draft.evidence_refs);
                        let card = format_draft_approval_card(
                            &draft,
                            &opp,
                            &contact,
                            &evidence_claims,
                            &coach_tips,
                            self.dry_run,
                        );
                        if let Err(e) = self
                            .send_review(
                                &format!(
                                    "review:d:{}:{}:{}",
                                    draft.id,
                                    draft.review_card_token(self.dry_run),
                                    self.dry_run
                                ),
                                card,
                            )
                            .await
                        {
                            report
                                .errors
                                .push(format!("Send approval card error: {}", e));
                        }
                    }
                }
                Err(e) => {
                    record_retry_failure(
                        &self.db,
                        &opp_id,
                        OpportunityStage::Researched.as_str(),
                        &e.to_string(),
                    )
                    .await;
                    report
                        .errors
                        .push(format!("Draft failed for {}: {}", opp.company, e));
                }
            }
        }
    }

    /// Fill ATS application forms (Greenhouse, Lever, Ashby, Workable) for high-scoring/researched
    /// opportunities, take a filled screenshot, handle CAPTCHAs or missing Answer Bank items,
    /// and send Telegram approval cards before submitting.
    async fn stage_apply(
        &self,
        profile: &UserProfile,
        opts: &RunOptions,
        report: &mut PipelineReport,
    ) {
        if self.browser_driver.is_none() || self.apply_llm.is_none() {
            return;
        }

        let candidates = OpportunityRepo::workflow_candidates(
            self.db.pool(),
            self.safety.min_score_threshold,
            opts.limit as i64,
            false,
        )
        .await
        .unwrap_or_default();

        for row in candidates {
            if self.is_paused() {
                break;
            }
            let Ok(opp) = OpportunityRepo::row_to_domain(&row) else {
                continue;
            };
            let opp_id = opp.id.to_string();

            if let Ok(existing) = ApplicationRepo::for_opportunity(self.db.pool(), &opp_id).await {
                if !existing.is_empty() {
                    continue;
                }
            }
            if !is_retry_eligible(&self.db, &opp_id, self.max_retries).await {
                continue;
            }

            let Some(ref raw_url) = opp.url else {
                continue;
            };
            if select_adapter(&opp.source, raw_url).is_none() {
                continue;
            }

            self.process_single_application(&opp, profile, None, report)
                .await;
        }
    }

    async fn process_single_application(
        &self,
        opp: &Opportunity,
        profile: &UserProfile,
        existing_app_id: Option<Id>,
        report: &mut PipelineReport,
    ) {
        let (Some(ref driver), Some(ref llm)) = (&self.browser_driver, &self.apply_llm) else {
            return;
        };
        let Some(ref raw_url) = opp.url else {
            return;
        };
        let Some(adapter) = select_adapter(&opp.source, raw_url) else {
            return;
        };

        let opp_id = opp.id.to_string();
        let app_id = existing_app_id.unwrap_or_default();
        let app_id_str = app_id.to_string();
        let platform = adapter.platform();
        let target_url = apply_form_url(&platform, raw_url);

        let snapshot = match driver
            .open_and_snapshot(&target_url, &self.screenshot_dir, &app_id_str)
            .await
        {
            Ok(s) => s,
            Err(e) => {
                record_retry_failure(&self.db, &opp_id, opp.stage.as_str(), &e.to_string()).await;
                report
                    .errors
                    .push(format!("Browser open failed ({}): {}", opp.company, e));
                return;
            }
        };

        let mut app = Application {
            id: app_id,
            opportunity_id: opp.id,
            platform: platform.clone(),
            status: ApplicationStatus::Filling,
            form_data: None,
            screenshot_path: snapshot.screenshot_path.clone(),
            submitted_at: None,
            created_at: Utc::now(),
        };

        if snapshot.captcha_detected {
            app.form_data = Some(serde_json::json!({"__captcha":true,"__apply_url":target_url}));
            let _ = ApplicationRepo::save(self.db.pool(), &app).await;
            let _ = AuditRepo::log(
                self.db.pool(),
                "captcha_detected",
                Some(&opp_id),
                Some(&serde_json::json!({"application_id": app_id_str, "url": target_url})),
            )
            .await;
            report.captchas_paused += 1;
            let _ = self.send_application_pause(&app, opp).await;
            return;
        }

        let saved_answers = AnswerBankRepo::all(self.db.pool())
            .await
            .unwrap_or_default();
        let dossier = DossierRepo::get_by_opportunity(self.db.pool(), &opp_id)
            .await
            .ok()
            .flatten();

        let plan = match adapter
            .prepare_fill_plan(
                &snapshot,
                profile,
                &saved_answers,
                dossier.as_ref(),
                opp,
                llm.as_ref(),
            )
            .await
        {
            Ok(p) => p,
            Err(e) => {
                report
                    .errors
                    .push(format!("ATS plan failed ({}): {}", opp.company, e));
                return;
            }
        };

        // Ask once on Telegram for any missing sensitive/unknown required question
        if let Some(first_q) = plan.missing_questions.first() {
            app.form_data = Some(serde_json::json!({
                "__pending_question": first_q.question,
                "__is_sensitive": first_q.is_sensitive,
                "__options": first_q.options,
                "filled_preview": plan.form_data,
            }));
            let _ = ApplicationRepo::save(self.db.pool(), &app).await;
            let _ = AuditRepo::log(
                self.db.pool(),
                "question_asked",
                Some(&opp_id),
                Some(&serde_json::json!({
                    "application_id": app_id_str,
                    "question": first_q.question,
                    "is_sensitive": first_q.is_sensitive,
                })),
            )
            .await;
            report.questions_asked += 1;

            let _ = self.send_application_pause(&app, opp).await;
            return;
        }

        // Fill the form and capture filled-form screenshot
        let outcome = match driver
            .fill_form(&plan.actions, &self.screenshot_dir, &app_id_str)
            .await
        {
            Ok(o) => o,
            Err(e) => {
                report
                    .errors
                    .push(format!("Browser fill failed ({}): {}", opp.company, e));
                return;
            }
        };

        app.screenshot_path = outcome.screenshot_path.clone();
        if !outcome.errors.is_empty() {
            app.status = ApplicationStatus::Failed;
            app.form_data = Some(serde_json::json!({"__fill_errors": outcome.errors}));
            let _ = ApplicationRepo::save(self.db.pool(), &app).await;
            report.errors.push(format!(
                "Incomplete form for {}: {}",
                opp.company,
                outcome.errors.join("; ")
            ));
            return;
        }

        if outcome.captcha_detected {
            app.form_data = Some(serde_json::json!({"__captcha":true,"__apply_url":target_url}));
            let _ = ApplicationRepo::save(self.db.pool(), &app).await;
            let _ = AuditRepo::log(
                self.db.pool(),
                "captcha_detected",
                Some(&opp_id),
                Some(&serde_json::json!({"application_id": app_id_str})),
            )
            .await;
            report.captchas_paused += 1;
            let _ = self.send_application_pause(&app, opp).await;
            return;
        }

        let mut form_meta = match plan.form_data {
            serde_json::Value::Object(m) => m,
            _ => serde_json::Map::new(),
        };
        form_meta.insert(
            "__submit_selector".to_string(),
            serde_json::Value::String(plan.submit_selector.clone()),
        );
        form_meta.insert(
            "__apply_url".to_string(),
            serde_json::Value::String(target_url),
        );
        form_meta.insert(
            "__review_token".into(),
            serde_json::json!(outcome.review_token),
        );
        app.form_data = Some(serde_json::Value::Object(form_meta));
        app.status = ApplicationStatus::PendingApproval;

        if let Err(e) = ApplicationRepo::save(self.db.pool(), &app).await {
            report.errors.push(format!("Save app error: {}", e));
            return;
        }
        let _ = OpportunityRepo::update_stage(
            self.db.pool(),
            &opp_id,
            OpportunityStage::PendingApproval,
        )
        .await;
        let _ = PipelineStateRepo::mark_clean(
            self.db.pool(),
            &opp_id,
            OpportunityStage::PendingApproval.as_str(),
        )
        .await;
        let _ = AuditRepo::log(
            self.db.pool(),
            "application_filled",
            Some(&opp_id),
            Some(&serde_json::json!({
                "application_id": app_id_str,
                "platform": platform.as_str(),
                "filled_count": outcome.filled_count,
                "screenshot_path": app.screenshot_path,
            })),
        )
        .await;
        report.applications_filled += 1;

        let ev = PipelineEvent::new(EventKind::ApplicationDrafted)
            .with_opportunity(opp.id)
            .with_data(serde_json::json!({
                "title": opp.title,
                "company": opp.company,
                "source": platform.as_str(),
                "application_id": app_id_str,
            }));
        let coach_tips = self.dispatch_coach_tips(&ev).unwrap_or_default();

        let src_key = platform.as_str();
        if self.auto_approve_sources.contains(&src_key) && !self.dry_run {
            match self
                .execute_approved_application(
                    &app,
                    opp,
                    ApprovalDecision::AutoOptIn { source: src_key },
                )
                .await
            {
                Ok(()) => report.applications_submitted += 1,
                Err(e) => report.errors.push(format!("Auto-submit error: {}", e)),
            }
        } else if self.channel.is_some() {
            let card = format_application_approval_card(&app, opp, &coach_tips, self.dry_run);
            if let Err(e) = self
                .send_review(&format!("review:a:{}:{}", app.id, self.dry_run), card)
                .await
            {
                report
                    .errors
                    .push(format!("Send application card error: {}", e));
            }
        }
    }

    /// Rebuild a form after answering missing questions or after the remote form changed.
    pub async fn prepare_application(&self, app_id: &str) -> anyhow::Result<PipelineReport> {
        let _run = self.run_lock.lock().await;
        let app = ApplicationRepo::get_by_id(self.db.pool(), app_id).await?;
        anyhow::ensure!(
            !matches!(
                app.status,
                ApplicationStatus::Submitted | ApplicationStatus::Skipped
            ),
            "Cannot prepare a completed or skipped application"
        );
        let row =
            OpportunityRepo::get_by_id(self.db.pool(), &app.opportunity_id.to_string()).await?;
        let opp = OpportunityRepo::row_to_domain(&row)?;
        let profile = ProfileRepo::load(self.db.pool())
            .await?
            .ok_or_else(|| anyhow::anyhow!("Ingest a profile first"))?;
        anyhow::ensure!(get_hired_store::repos::ActionRepo::get(self.db.pool(), &format!("app:{}", app.id)).await?.is_none(), "A submission intent exists; inspect the ATS and reconcile the original application before preparing another");
        // A new identifier invalidates old approval cards for the previous form revision.
        ApplicationRepo::update_status(self.db.pool(), app_id, ApplicationStatus::Skipped, None)
            .await?;
        let mut report = PipelineReport::default();
        self.process_single_application(&opp, &profile, None, &mut report)
            .await;
        if !report.errors.is_empty() {
            ApplicationRepo::update_status(self.db.pool(), app_id, ApplicationStatus::Failed, None)
                .await?;
            anyhow::bail!("Form preparation failed: {}", report.errors.join("; "));
        }
        Ok(report)
    }

    /// Approve a pending ATS application via [`ApprovalGate`] and submit through [`submit_application`].
    pub async fn approve_application(
        &self,
        app_id: &str,
        approver: &str,
        channel_name: &str,
    ) -> anyhow::Result<String> {
        self.approve_application_revision(app_id, approver, channel_name, None)
            .await
    }

    /// Check the preview against the exact form and role used for submission.
    pub async fn approve_reviewed_application(
        &self,
        review: &ApplicationReview,
    ) -> anyhow::Result<String> {
        self.approve_application_revision(
            &review.application.id,
            "tui:operator",
            "tui",
            Some(review),
        )
        .await
    }

    async fn approve_application_revision(
        &self,
        app_id: &str,
        approver: &str,
        channel_name: &str,
        review: Option<&ApplicationReview>,
    ) -> anyhow::Result<String> {
        let _action = self.action_lock.lock().await;
        anyhow::ensure!(
            !*self.stopping.borrow(),
            "Service is reloading or stopping; retry after it is ready"
        );
        let app = ApplicationRepo::get_by_id(self.db.pool(), app_id).await?;
        if matches!(
            app.status,
            ApplicationStatus::Submitted | ApplicationStatus::Skipped
        ) {
            return Ok(format!(
                "Application {} is already in status {:?}",
                app_id, app.status
            ));
        }

        anyhow::ensure!(
            app.status == ApplicationStatus::PendingApproval,
            "Application must be filled and reviewed before approval (status: {:?})",
            app.status
        );
        let opp_row =
            OpportunityRepo::get_by_id(self.db.pool(), &app.opportunity_id.to_string()).await?;
        let opp = OpportunityRepo::row_to_domain(&opp_row)?;

        if let Some(review) = review {
            anyhow::ensure!(
                ApplicationRepo::row_to_domain(&review.application)? == app
                    && review.title == opp.title
                    && review.company == opp.company
                    && review.url == opp.url,
                "Application changed. Refresh and review the form again."
            );
        }
        self.record_choice(app_id, &app.opportunity_id.to_string(), "approve", None)
            .await?;
        self.execute_approved_application(
            &app,
            &opp,
            ApprovalDecision::Human {
                approver: approver.to_string(),
                channel: channel_name.to_string(),
            },
        )
        .await?;

        Ok(format!(
            "{} {:?} application for {} at {}",
            if self.dry_run {
                "Simulated submission of"
            } else {
                "Submitted"
            },
            app.platform,
            opp.title,
            opp.company
        ))
    }

    async fn execute_approved_application(
        &self,
        app: &Application,
        opp: &Opportunity,
        decision: ApprovalDecision,
    ) -> anyhow::Result<()> {
        let driver = self.browser_driver.as_ref().ok_or_else(|| {
            anyhow::anyhow!(
                "No BrowserDriver configured (configure Playwright sidecar or use --faux)"
            )
        })?;

        if !self.dry_run {
            let submitted_today =
                DailyStatsRepo::get_today(self.db.pool(), "applications_submitted").await?;
            if submitted_today >= self.safety.daily_application_cap as i64 {
                anyhow::bail!(
                    "Daily application cap ({}) reached; try again tomorrow",
                    self.safety.daily_application_cap
                );
            }
        }

        let submit_selector = app
            .form_data
            .as_ref()
            .and_then(|v| v.get("__submit_selector"))
            .and_then(|v| v.as_str())
            .unwrap_or("button[type=\"submit\"]")
            .to_string();

        let url = app
            .form_data
            .as_ref()
            .and_then(|v| v.get("__apply_url"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| opp.url.clone())
            .unwrap_or_default();

        let req = SubmitRequest {
            application_id: app.id,
            opportunity_id: opp.id,
            company: opp.company.clone(),
            title: opp.title.clone(),
            url,
            submit_selector,
            screenshot_dir: self.screenshot_dir.clone(),
            review_token: app
                .form_data
                .as_ref()
                .and_then(|v| v.get("__review_token"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
        };

        let action_id = format!("app:{}", app.id);
        let approved = self.approval_gate.read().await.mint(req, decision)?;
        if !self.dry_run
            && get_hired_store::repos::ActionRepo::get(self.db.pool(), &action_id)
                .await?
                .is_none()
        {
            anyhow::ensure!(
                get_hired_store::repos::ActionRepo::claim_capped(
                    self.db.pool(),
                    &action_id,
                    None,
                    &serde_json::to_string(app)?,
                    self.safety.daily_application_cap,
                    true
                )
                .await?,
                "Application daily reservation cap reached or approval in progress"
            );
        }
        let outcome = submit_application(driver.as_ref(), approved).await?;

        let app_id_str = app.id.to_string();
        let opp_id_str = opp.id.to_string();

        if outcome.captcha_detected {
            let mut metadata = app.form_data.clone().unwrap_or_default();
            metadata["__captcha"] = true.into();
            ApplicationRepo::update_filled(
                self.db.pool(),
                &app_id_str,
                Some(&metadata),
                outcome.screenshot_path.as_deref(),
                ApplicationStatus::Filling,
            )
            .await?;
            let _ = AuditRepo::log(
                self.db.pool(),
                "captcha_detected",
                Some(&opp_id_str),
                Some(&serde_json::json!({"application_id": app_id_str})),
            )
            .await;
            if let Some(ref ch) = self.channel {
                let _ = ch
                    .send(format_captcha_alert(
                        app,
                        opp,
                        outcome.screenshot_path.as_deref(),
                    ))
                    .await;
            }
            anyhow::bail!("CAPTCHA detected on submit; paused for human completion");
        }

        if self.dry_run {
            DailyStatsRepo::increment_today(self.db.pool(), "applications_dry_run", 1).await?;
            AuditRepo::log(
                self.db.pool(),
                "application_dry_run",
                Some(&opp_id_str),
                Some(&serde_json::json!({"application_id": app_id_str})),
            )
            .await?;
            return Ok(());
        }
        anyhow::ensure!(
            outcome.submitted,
            "Submission was not confirmed: {}",
            outcome
                .confirmation_text
                .as_deref()
                .unwrap_or("no success receipt")
        );
        get_hired_store::repos::ActionRepo::receipt(
            self.db.pool(),
            &action_id,
            &serde_json::to_string(&outcome)?,
        )
        .await?;
        let mut saved = app.clone();
        let mut metadata = saved
            .form_data
            .take()
            .unwrap_or_else(|| serde_json::json!({}));
        metadata["__submission_receipt"] = serde_json::to_value(&outcome)?;
        saved.form_data = Some(metadata);
        ApplicationRepo::save(self.db.pool(), &saved).await?;
        let now = Utc::now().to_rfc3339();
        ApplicationRepo::update_status(
            self.db.pool(),
            &app_id_str,
            ApplicationStatus::Submitted,
            Some(&now),
        )
        .await?;
        OpportunityRepo::update_stage(self.db.pool(), &opp_id_str, OpportunityStage::Completed)
            .await?;
        let _ = PipelineStateRepo::mark_clean(
            self.db.pool(),
            &opp_id_str,
            OpportunityStage::Completed.as_str(),
        )
        .await;

        let metric = if self.dry_run {
            "applications_dry_run"
        } else {
            "applications_submitted"
        };
        DailyStatsRepo::increment_today(self.db.pool(), metric, 1).await?;

        let _ = AuditRepo::log(
            self.db.pool(),
            "application_submitted",
            Some(&opp_id_str),
            Some(&serde_json::json!({
                "application_id": app_id_str,
                "platform": app.platform.as_str(),
                "dry_run": self.dry_run,
            })),
        )
        .await;

        Ok(())
    }

    /// Skip an application and mark its opportunity skipped.
    pub async fn skip_application(&self, app_id: &str) -> anyhow::Result<()> {
        let app = ApplicationRepo::get_by_id(self.db.pool(), app_id).await?;
        anyhow::ensure!(
            !matches!(app.status, ApplicationStatus::Submitted),
            "Cannot skip a submitted application"
        );
        self.record_choice(app_id, &app.opportunity_id.to_string(), "skip", None)
            .await?;
        ApplicationRepo::update_status(self.db.pool(), app_id, ApplicationStatus::Skipped, None)
            .await?;
        let _ = AuditRepo::log(
            self.db.pool(),
            "application_skipped",
            Some(&app.opportunity_id.to_string()),
            Some(&serde_json::json!({"application_id": app_id})),
        )
        .await;
        Ok(())
    }

    /// Mark a CAPTCHA-paused application as manually submitted by the user.
    pub async fn mark_application_completed(&self, app_id: &str) -> anyhow::Result<()> {
        let app = ApplicationRepo::get_by_id(self.db.pool(), app_id).await?;
        anyhow::ensure!(
            !matches!(
                app.status,
                ApplicationStatus::Submitted | ApplicationStatus::Skipped
            ),
            "Cannot complete a submitted or skipped application"
        );
        let now = Utc::now().to_rfc3339();
        ApplicationRepo::update_status(
            self.db.pool(),
            app_id,
            ApplicationStatus::Submitted,
            Some(&now),
        )
        .await?;
        OpportunityRepo::update_stage(
            self.db.pool(),
            &app.opportunity_id.to_string(),
            OpportunityStage::Completed,
        )
        .await?;
        if app
            .form_data
            .as_ref()
            .is_some_and(|fields| fields["__captcha"] == true)
        {
            get_hired_store::repos::ActionRepo::receipt(
                self.db.pool(),
                &format!("app:{app_id}"),
                &serde_json::json!({"verification": "operator_reported", "submitted_at": now})
                    .to_string(),
            )
            .await?;
        }
        let _ = AuditRepo::log(
            self.db.pool(),
            "application_manual_completed",
            Some(&app.opportunity_id.to_string()),
            Some(&serde_json::json!({"application_id": app_id})),
        )
        .await;
        Ok(())
    }

    /// Save a Telegram user's one-time Answer Bank response and immediately resume filling the paused application.
    pub async fn answer_and_resume_application(
        &self,
        app_id: &str,
        question_pattern: &str,
        answer: &str,
        is_sensitive: bool,
    ) -> anyhow::Result<()> {
        AnswerBankRepo::upsert(
            self.db.pool(),
            &Id::new().to_string(),
            question_pattern,
            answer,
            is_sensitive,
        )
        .await?;

        let app = ApplicationRepo::get_by_id(self.db.pool(), app_id).await?;
        let opp_row =
            OpportunityRepo::get_by_id(self.db.pool(), &app.opportunity_id.to_string()).await?;
        let opp = OpportunityRepo::row_to_domain(&opp_row)?;
        let profile = ProfileRepo::load(self.db.pool())
            .await?
            .unwrap_or_else(|| UserProfile::new("Candidate", "candidate@example.com"));

        let mut report = PipelineReport::default();
        self.process_single_application(&opp, &profile, Some(app.id), &mut report)
            .await;
        if !report.errors.is_empty() {
            anyhow::bail!("Resume application errors: {}", report.errors.join("; "));
        }
        Ok(())
    }

    /// Check Gmail threads for replies and prepare due follow-ups (max 2, ~5 days apart).
    async fn stage_track_and_followup(&self, profile: &UserProfile, report: &mut PipelineReport) {
        if let Some(ref sender) = self.email_sender {
            if let Ok(awaiting) = SentMessageRepo::awaiting_reply(self.db.pool()).await {
                for sent in awaiting {
                    if self.is_paused() {
                        break;
                    }
                    let Some(ref thread_id) = sent.gmail_thread_id else {
                        continue;
                    };
                    match sender.check_thread_replies(thread_id).await {
                        Ok(status) if status.replied => {
                            let snippet = status
                                .snippet
                                .unwrap_or_else(|| "(reply received)".to_string());
                            let _ = SentMessageRepo::mark_reply_detected(
                                self.db.pool(),
                                &sent.id,
                                &snippet,
                            )
                            .await;
                            let _ = FollowupRepo::cancel_for_draft(self.db.pool(), &sent.draft_id)
                                .await;
                            let _ = OpportunityRepo::update_stage(
                                self.db.pool(),
                                &sent.opportunity_id,
                                OpportunityStage::Completed,
                            )
                            .await;
                            let _ = AuditRepo::log(
                                self.db.pool(),
                                "reply_detected",
                                Some(&sent.opportunity_id),
                                Some(&serde_json::json!({
                                    "recipient": sent.recipient_email,
                                    "thread_id": thread_id,
                                    "snippet": snippet,
                                })),
                            )
                            .await;
                            let _ = self
                                .record_choice(
                                    &format!("outcome:{}", sent.opportunity_id),
                                    &sent.opportunity_id,
                                    "replied",
                                    None,
                                )
                                .await;
                            report.replies_detected += 1;

                            if let Some(ref ch) = self.channel {
                                let company = OpportunityRepo::get_by_id(
                                    self.db.pool(),
                                    &sent.opportunity_id,
                                )
                                .await
                                .map(|o| o.company)
                                .unwrap_or_else(|_| "Company".to_string());
                                let alert = format_reply_alert(
                                    &company,
                                    &sent.recipient_email,
                                    &sent.recipient_email,
                                    &snippet,
                                );
                                let _ = ch.send(alert).await;
                            }
                        }
                        Ok(_) => {}
                        Err(e) => {
                            report
                                .errors
                                .push(format!("Reply check failed ({}): {}", thread_id, e));
                        }
                    }
                }
            }
        }

        let Some(ref fu_gen) = self.followup_gen else {
            return;
        };

        let due_list = match FollowupRepo::due(self.db.pool()).await {
            Ok(d) => d,
            Err(e) => {
                report.errors.push(format!("Load followups error: {}", e));
                return;
            }
        };

        for fu in due_list {
            if self.is_paused() {
                break;
            }
            if fu.followup_number > self.safety.max_followups as i32 {
                let _ = FollowupRepo::cancel_for_draft(self.db.pool(), &fu.draft_id).await;
                continue;
            }
            let Ok(orig_draft) = DraftRepo::get_by_id(self.db.pool(), &fu.draft_id).await else {
                continue;
            };
            let Ok(opp_row) =
                OpportunityRepo::get_by_id(self.db.pool(), &orig_draft.opportunity_id.to_string())
                    .await
            else {
                continue;
            };
            let Ok(opp) = OpportunityRepo::row_to_domain(&opp_row) else {
                continue;
            };
            let contacts = ContactRepo::for_opportunity(
                self.db.pool(),
                &orig_draft.opportunity_id.to_string(),
            )
            .await
            .unwrap_or_default();
            let Some(contact) = contacts.into_iter().find(|c| c.id == orig_draft.contact_id) else {
                continue;
            };

            match fu_gen
                .generate(&orig_draft, &opp, &contact, profile, fu.followup_number)
                .await
            {
                Ok(mut fu_draft) => {
                    fu_draft.hook = Some(format!("Follow-up #{}", fu.followup_number));
                    if DraftRepo::insert(self.db.pool(), &fu_draft).await.is_ok() {
                        let _ = FollowupRepo::mark_sent(self.db.pool(), &fu.id).await;
                        let _ = AuditRepo::log(
                            self.db.pool(),
                            "followup_prepared",
                            Some(&opp.id.to_string()),
                            Some(&serde_json::json!({
                                "draft_id": fu_draft.id.to_string(),
                                "followup_number": fu.followup_number,
                            })),
                        )
                        .await;
                        report.followups_prepared += 1;

                        if self.channel.is_some() {
                            let claims = lookup_evidence_claims(profile, &fu_draft.evidence_refs);
                            let card = format_draft_approval_card(
                                &fu_draft,
                                &opp,
                                &contact,
                                &claims,
                                &[format!(
                                    "Follow-up #{} of {}",
                                    fu.followup_number, self.safety.max_followups
                                )],
                                self.dry_run,
                            );
                            let _ = self
                                .send_review(
                                    &format!(
                                        "review:d:{}:{}:{}",
                                        fu_draft.id,
                                        fu_draft.review_card_token(self.dry_run),
                                        self.dry_run
                                    ),
                                    card,
                                )
                                .await;
                        }
                    }
                }
                Err(e) => {
                    report
                        .errors
                        .push(format!("Followup generation failed: {}", e));
                }
            }
        }
    }

    async fn send_review(&self, key: &str, card: Outbound) -> anyhow::Result<()> {
        use get_hired_store::repos::LearningRepo;
        let marker = if key.starts_with("review:d:") {
            card.metadata
                .as_ref()
                .and_then(|m| m.get("draft_id"))
                .and_then(|v| v.as_str())
                .map(|id| format!("notified:d:{id}:{}", self.dry_run))
        } else if key.starts_with("review:a:") {
            card.metadata
                .as_ref()
                .and_then(|m| m.get("application_id"))
                .and_then(|v| v.as_str())
                .map(|id| format!("notified:a:{id}:{}", self.dry_run))
        } else {
            None
        };
        if LearningRepo::state(self.db.pool(), key).await?.is_some() {
            if let Some(marker) = marker {
                LearningRepo::set_state(self.db.pool(), &marker, "delivered").await?;
            }
            return Ok(());
        }
        if let Some(channel) = &self.channel {
            channel.send(card).await?;
            LearningRepo::set_state(self.db.pool(), key, "delivered").await?;
            if let Some(marker) = marker {
                LearningRepo::set_state(self.db.pool(), &marker, "delivered").await?;
            }
        }
        Ok(())
    }

    async fn send_application_pause(
        &self,
        app: &Application,
        opp: &Opportunity,
    ) -> anyhow::Result<()> {
        let metadata = app.form_data.as_ref();
        if let Some(question) = metadata
            .and_then(|m| m.get("__pending_question"))
            .and_then(|v| v.as_str())
        {
            let options: Vec<String> = metadata
                .and_then(|m| m.get("__options"))
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            let sensitive = metadata
                .and_then(|m| m.get("__is_sensitive"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            self.send_review(
                &format!("question:{}:{question}", app.id),
                format_question_prompt(app, opp, question, &options, sensitive),
            )
            .await
        } else if metadata
            .and_then(|m| m.get("__captcha"))
            .and_then(|v| v.as_bool())
            == Some(true)
        {
            self.send_review(
                &format!("captcha:{}", app.id),
                format_captcha_alert(app, opp, app.screenshot_path.as_deref()),
            )
            .await
        } else {
            self.send_review(&format!("attention:{}:{}", app.id, app.status.as_str()), Outbound { kind: OutboundKind::StatusUpdate, text: format!("Application {} for {} at {} needs attention. Inspect get-hired apply show {} and use apply prepare {} after correcting answers or browser errors.", app.id, opp.title, opp.company, app.id, app.id), buttons: vec![], metadata: None }).await
        }
    }

    async fn deliver_pending_reviews(&self, profile: &UserProfile, report: &mut PipelineReport) {
        if self.channel.is_none() || self.is_paused() {
            return;
        }
        for status in [
            DraftStatus::PendingApproval,
            DraftStatus::Edited,
            DraftStatus::Generated,
        ] {
            if let Ok(drafts) =
                DraftRepo::unnotified(self.db.pool(), status, self.dry_run, 100).await
            {
                for draft in drafts {
                    let result = async {
                        let row = OpportunityRepo::get_by_id(
                            self.db.pool(),
                            &draft.opportunity_id.to_string(),
                        )
                        .await?;
                        let opp = OpportunityRepo::row_to_domain(&row)?;
                        let contact = ContactRepo::for_opportunity(self.db.pool(), &row.id)
                            .await?
                            .into_iter()
                            .find(|c| c.id == draft.contact_id)
                            .ok_or_else(|| anyhow::anyhow!("Draft recipient missing"))?;
                        let claims = lookup_evidence_claims(profile, &draft.evidence_refs);
                        let card = format_draft_approval_card(
                            &draft,
                            &opp,
                            &contact,
                            &claims,
                            &[],
                            self.dry_run,
                        );
                        self.send_review(
                            &format!(
                                "review:d:{}:{}:{}",
                                draft.id,
                                draft.review_card_token(self.dry_run),
                                self.dry_run
                            ),
                            card,
                        )
                        .await
                    }
                    .await;
                    if let Err(error) = result {
                        report
                            .errors
                            .push(format!("Pending draft notification: {error}"));
                    }
                }
            }
        }
        for status in [ApplicationStatus::Filling, ApplicationStatus::Failed] {
            if let Ok(apps) = ApplicationRepo::attention_queue(self.db.pool(), status, 100).await {
                for app in apps {
                    let result = async {
                        let row = OpportunityRepo::get_by_id(
                            self.db.pool(),
                            &app.opportunity_id.to_string(),
                        )
                        .await?;
                        let opp = OpportunityRepo::row_to_domain(&row)?;
                        self.send_application_pause(&app, &opp).await
                    }
                    .await;
                    if let Err(error) = result {
                        report
                            .errors
                            .push(format!("Application attention notification: {error}"));
                    }
                }
            }
        }
        if let Ok(apps) = ApplicationRepo::unnotified(
            self.db.pool(),
            ApplicationStatus::PendingApproval,
            self.dry_run,
            100,
        )
        .await
        {
            for app in apps {
                let result = async {
                    let row =
                        OpportunityRepo::get_by_id(self.db.pool(), &app.opportunity_id.to_string())
                            .await?;
                    let opp = OpportunityRepo::row_to_domain(&row)?;
                    self.send_review(
                        &format!("review:a:{}:{}", app.id, self.dry_run),
                        format_application_approval_card(&app, &opp, &[], self.dry_run),
                    )
                    .await
                }
                .await;
                if let Err(error) = result {
                    report
                        .errors
                        .push(format!("Pending application notification: {error}"));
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

        let summary = self.build_outreach_summary().await;
        let item_count = items.len();
        let messages = format_digest_with_status(&items, Some(&summary), self.dry_run);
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

    async fn build_outreach_summary(&self) -> OutreachStatusSummary {
        let metric = if self.dry_run {
            "emails_dry_run"
        } else {
            "emails_sent"
        };
        let emails_sent_today = DailyStatsRepo::get_today(self.db.pool(), metric)
            .await
            .unwrap_or(0);
        let total_replies = SentMessageRepo::count_replies(self.db.pool())
            .await
            .unwrap_or(0);
        let pending_approvals =
            DraftRepo::by_status(self.db.pool(), DraftStatus::PendingApproval, 100)
                .await
                .map(|v| v.len())
                .unwrap_or(0);
        let scheduled_followups = FollowupRepo::recent(self.db.pool(), 100)
            .await
            .map(|v| v.into_iter().filter(|f| f.status == "scheduled").count())
            .unwrap_or(0);
        let recent_replies = SentMessageRepo::recent(self.db.pool(), 20)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.reply_detected)
            .map(|m| {
                (
                    m.recipient_email,
                    m.reply_snippet.unwrap_or_else(|| "Replied".to_string()),
                )
            })
            .collect();

        OutreachStatusSummary {
            emails_sent_today,
            total_replies,
            pending_approvals,
            scheduled_followups,
            recent_replies,
        }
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
                self.dispatch_coach_tips(&ev).unwrap_or_default()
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

    /// Approve a pending draft through [`ApprovalGate`] and send (or mark DM sent).
    pub async fn approve_draft(
        &self,
        draft_id: &str,
        approver: &str,
        channel_name: &str,
    ) -> anyhow::Result<String> {
        self.approve_draft_revision(draft_id, approver, channel_name, None, None)
            .await
    }

    /// Bind dashboard approval to the message and destination the operator saw.
    pub async fn approve_reviewed_draft(&self, review: &DraftReview) -> anyhow::Result<String> {
        self.approve_draft_revision(&review.draft.id, "tui:operator", "tui", None, Some(review))
            .await
    }

    async fn approve_draft_revision(
        &self,
        draft_id: &str,
        approver: &str,
        channel_name: &str,
        expected_revision: Option<&str>,
        review: Option<&DraftReview>,
    ) -> anyhow::Result<String> {
        let _action = self.action_lock.lock().await;
        anyhow::ensure!(
            !*self.stopping.borrow(),
            "Service is reloading or stopping; retry after it is ready"
        );
        let draft = DraftRepo::get_by_id(self.db.pool(), draft_id).await?;
        if channel_name == "telegram" && draft.channel == MessageChannel::Email {
            let card_token = draft.review_card_token(self.dry_run);
            anyhow::ensure!(
                expected_revision == Some(card_token.as_str()),
                "This approval is stale or missing its review card. Use the latest Telegram card or review the draft in the console"
            );
        }
        if draft.status == DraftStatus::Sent || draft.status == DraftStatus::Skipped {
            return Ok(format!(
                "Draft {} is already in status {:?}",
                draft_id, draft.status
            ));
        }

        let opp_row =
            OpportunityRepo::get_by_id(self.db.pool(), &draft.opportunity_id.to_string()).await?;
        let opp = OpportunityRepo::row_to_domain(&opp_row)?;
        let contacts =
            ContactRepo::for_opportunity(self.db.pool(), &draft.opportunity_id.to_string()).await?;
        let contact = contacts
            .into_iter()
            .find(|c| c.id == draft.contact_id)
            .ok_or_else(|| anyhow::anyhow!("Contact {} not found", draft.contact_id))?;
        if let Some(review) = review {
            anyhow::ensure!(
                draft.channel == MessageChannel::Email
                    && DraftRepo::row_to_domain(&review.draft)? == draft
                    && review.destination == contact.email
                    && review.name == contact.name
                    && review.title == opp.title
                    && review.company == opp.company,
                "Draft or recipient changed. Refresh and review the email again."
            );
        }
        let profile = ProfileRepo::load(self.db.pool())
            .await?
            .ok_or_else(|| anyhow::anyhow!("Ingest a profile before approving outreach"))?;

        if !self.dry_run
            && get_hired_store::repos::ActionRepo::get(self.db.pool(), draft_id)
                .await?
                .and_then(|a| a.receipt)
                .is_none()
            && self
                .email_sender
                .as_ref()
                .is_some_and(|sender| !sender.is_mock())
        {
            if let Some(drafter) = &self.drafter {
                drafter.verify_existing(&draft, &profile).await?;
            }
        }
        self.record_choice(draft_id, &draft.opportunity_id.to_string(), "approve", None)
            .await?;
        self.execute_approved_draft(
            &draft,
            &opp,
            &contact,
            &profile,
            ApprovalDecision::Human {
                approver: approver.to_string(),
                channel: channel_name.to_string(),
            },
        )
        .await?;

        Ok(format!(
            "{} email to {} ({})",
            if self.dry_run {
                "Simulated"
            } else {
                "Processed"
            },
            contact.name,
            opp.company
        ))
    }

    async fn execute_approved_draft(
        &self,
        draft: &Draft,
        opp: &Opportunity,
        contact: &Contact,
        profile: &UserProfile,
        decision: ApprovalDecision,
    ) -> anyhow::Result<()> {
        let draft_id_str = draft.id.to_string();
        let opp_id_str = opp.id.to_string();
        let contact_id_str = contact.id.to_string();

        if draft.channel == MessageChannel::Email {
            let sender = self.email_sender.as_ref().ok_or_else(|| {
                anyhow::anyhow!(
                    "No EmailSender configured (configure Gmail OAuth or run with --faux)"
                )
            })?;
            if !self.dry_run && !sender.is_mock() {
                anyhow::ensure!(get_hired_outreach::dossier::has_email_provenance(contact), "Contact email lacks observed source provenance; research or correct the contact before sending");
            }
            let to_email = contact.email.as_deref().ok_or_else(|| {
                anyhow::anyhow!("Contact '{}' has no email address", contact.name)
            })?;

            let is_followup = draft
                .hook
                .as_deref()
                .map(|h| h.starts_with("Follow-up"))
                .unwrap_or(false);
            let existing_thread = if is_followup {
                SentMessageRepo::thread_for_contact(self.db.pool(), &opp_id_str, &contact_id_str)
                    .await?
            } else {
                None
            };

            if existing_thread.is_none()
                && get_hired_store::repos::ActionRepo::get(self.db.pool(), &draft_id_str)
                    .await?
                    .and_then(|a| a.receipt)
                    .is_none()
                && SentMessageRepo::has_contacted(self.db.pool(), &contact_id_str, to_email).await?
            {
                anyhow::bail!(
                    "Refusing repeat cold contact to {} ({})",
                    contact.name,
                    to_email
                );
            }

            if !self.dry_run {
                let sent_today = DailyStatsRepo::get_today(self.db.pool(), "emails_sent").await?;
                if sent_today >= self.safety.daily_email_cap as i64 {
                    anyhow::bail!(
                        "Daily email cap ({}) reached; try again tomorrow",
                        self.safety.daily_email_cap
                    );
                }
            }

            if let Some(thread) = &existing_thread {
                anyhow::ensure!(
                    !sender.check_thread_replies(thread).await?.replied,
                    "A reply arrived; follow-up delivery cancelled"
                );
            }
            let from_email = self
                .sender_email
                .clone()
                .unwrap_or_else(|| profile.email.clone());
            let payload = EmailPayload {
                to: to_email.to_string(),
                from: from_email,
                subject: draft
                    .subject
                    .clone()
                    .unwrap_or_else(|| format!("{} — {}", opp.title, opp.company)),
                body: draft.body.clone(),
                thread_id: existing_thread.clone(),
            };

            let payload_json = serde_json::to_string(&payload)?;
            let approved = self.approval_gate.read().await.mint(payload, decision)?;
            let receipt = if self.dry_run {
                sender.send_email(approved).await?
            } else if let Some(action) =
                get_hired_store::repos::ActionRepo::get(self.db.pool(), &draft_id_str).await?
            {
                let saved = action.receipt.ok_or_else(|| anyhow::anyhow!("Delivery outcome is unknown for {draft_id_str}; inspect Gmail, then use actions reconcile or actions retry after confirming no delivery"))?;
                serde_json::from_str(&saved)?
            } else {
                anyhow::ensure!(
                    sender.can_deliver(),
                    "Connect Gmail with /connect gmail before approving an email for delivery"
                );
                let recipient_key = if is_followup {
                    None
                } else {
                    Some(to_email.trim().to_lowercase())
                };
                anyhow::ensure!(
                    get_hired_store::repos::ActionRepo::claim_capped(
                        self.db.pool(),
                        &draft_id_str,
                        recipient_key.as_deref(),
                        &payload_json,
                        self.safety.daily_email_cap,
                        false
                    )
                    .await?,
                    "Another delivery to this recipient is already recorded or in progress"
                );
                let receipt = sender.send_email(approved).await?;
                get_hired_store::repos::ActionRepo::receipt(
                    self.db.pool(),
                    &draft_id_str,
                    &serde_json::to_string(&receipt)?,
                )
                .await?;
                receipt
            };
            if receipt.dry_run {
                DailyStatsRepo::increment_today(self.db.pool(), "emails_dry_run", 1).await?;
                AuditRepo::log(
                    self.db.pool(),
                    "message_dry_run",
                    Some(&opp_id_str),
                    Some(&serde_json::json!({"draft_id": draft_id_str})),
                )
                .await?;
                return Ok(());
            }

            if !is_followup {
                SentMessageRepo::record_sent(
                    self.db.pool(),
                    &Id::new().to_string(),
                    &draft_id_str,
                    &opp_id_str,
                    &contact_id_str,
                    to_email,
                    Some(&receipt.gmail_message_id),
                    Some(&receipt.gmail_thread_id),
                )
                .await?;
            }

            let stat_metric = if receipt.dry_run {
                "emails_dry_run"
            } else {
                "emails_sent"
            };
            DailyStatsRepo::increment_today(self.db.pool(), stat_metric, 1).await?;

            let next_fu_num = if is_followup {
                draft
                    .hook
                    .as_deref()
                    .and_then(|h| h.strip_prefix("Follow-up #"))
                    .and_then(|n| n.parse::<i32>().ok())
                    .unwrap_or(1)
                    + 1
            } else {
                1
            };

            if next_fu_num <= self.safety.max_followups as i32 {
                let orig_draft_id = if is_followup {
                    SentMessageRepo::original_for_contact(
                        self.db.pool(),
                        &opp_id_str,
                        &contact_id_str,
                    )
                    .await?
                    .map(|m| m.draft_id)
                    .unwrap_or_else(|| draft_id_str.clone())
                } else {
                    draft_id_str.clone()
                };

                let scheduled_at = (Utc::now()
                    + Duration::days(self.safety.followup_interval_days as i64))
                .to_rfc3339();
                FollowupRepo::schedule(
                    self.db.pool(),
                    &Id::new().to_string(),
                    &orig_draft_id,
                    &contact_id_str,
                    next_fu_num,
                    &scheduled_at,
                )
                .await?;
                let _ = AuditRepo::log(
                    self.db.pool(),
                    "followup_scheduled",
                    Some(&opp_id_str),
                    Some(&serde_json::json!({
                        "followup_number": next_fu_num,
                        "scheduled_at": scheduled_at,
                    })),
                )
                .await;
            }
        } else {
            anyhow::bail!("Social delivery requires a manual handoff. Run drafts handoff ID, send the reviewed message in the platform, then record it with drafts complete ID --receipt NOTE.");
        }

        DraftRepo::update_status(self.db.pool(), &draft_id_str, DraftStatus::Sent).await?;
        OpportunityRepo::update_stage(self.db.pool(), &opp_id_str, OpportunityStage::Tracking)
            .await?;
        let _ = PipelineStateRepo::mark_clean(
            self.db.pool(),
            &opp_id_str,
            OpportunityStage::Tracking.as_str(),
        )
        .await;
        let _ = AuditRepo::log(
            self.db.pool(),
            "message_sent",
            Some(&opp_id_str),
            Some(&serde_json::json!({
                "draft_id": draft_id_str,
                "channel": draft.channel.as_str(),
                "dry_run": self.dry_run,
            })),
        )
        .await;

        Ok(())
    }

    /// Export exact reviewed recipient/message for manual social-platform delivery.
    pub async fn draft_handoff(&self, draft_id: &str) -> anyhow::Result<serde_json::Value> {
        let draft = DraftRepo::get_by_id(self.db.pool(), draft_id).await?;
        anyhow::ensure!(
            draft.channel != MessageChannel::Email,
            "Email drafts use approve with Gmail"
        );
        let contacts =
            ContactRepo::for_opportunity(self.db.pool(), &draft.opportunity_id.to_string()).await?;
        let contact = contacts
            .into_iter()
            .find(|c| c.id == draft.contact_id)
            .ok_or_else(|| anyhow::anyhow!("Draft contact missing"))?;
        let recipient = match draft.channel {
            MessageChannel::LinkedIn => contact.linkedin,
            MessageChannel::Twitter => contact.twitter,
            _ => None,
        };
        Ok(
            serde_json::json!({"draft_id": draft.id, "channel": draft.channel, "recipient": recipient, "name": contact.name, "body": draft.body, "instructions": "Review the recipient and message, send in the platform yourself, then run drafts complete ID --receipt URL_OR_NOTE"}),
        )
    }

    pub async fn complete_manual_draft(&self, draft_id: &str, receipt: &str) -> anyhow::Result<()> {
        anyhow::ensure!(
            !receipt.trim().is_empty(),
            "A manual delivery receipt or note is required"
        );
        let draft = DraftRepo::get_by_id(self.db.pool(), draft_id).await?;
        anyhow::ensure!(
            draft.channel != MessageChannel::Email && draft.status != DraftStatus::Skipped,
            "Only pending manual DM drafts can be completed"
        );
        DraftRepo::update_status(self.db.pool(), draft_id, DraftStatus::Sent).await?;
        AuditRepo::log(self.db.pool(), "manual_dm_delivery_reported", Some(&draft.opportunity_id.to_string()), Some(&serde_json::json!({"draft_id":draft_id,"receipt":receipt,"verification":"operator_reported"}))).await?;
        self.record_choice(draft_id, &draft.opportunity_id.to_string(), "approve", None)
            .await?;
        Ok(())
    }

    /// Replace a stale draft with freshly verified text and evidence under a new approval ID.
    pub async fn regenerate_draft(&self, draft_id: &str) -> anyhow::Result<String> {
        let _action = self.action_lock.lock().await;
        anyhow::ensure!(
            !*self.stopping.borrow(),
            "Service is reloading or stopping; retry after it is ready"
        );
        let old = DraftRepo::get_by_id(self.db.pool(), draft_id).await?;
        anyhow::ensure!(
            !matches!(old.status, DraftStatus::Sent | DraftStatus::Skipped),
            "Only pending drafts can be regenerated"
        );
        anyhow::ensure!(
            get_hired_store::repos::ActionRepo::get(self.db.pool(), draft_id)
                .await?
                .is_none(),
            "A delivery intent exists; reconcile it before replacing this draft"
        );
        let profile = ProfileRepo::load(self.db.pool())
            .await?
            .ok_or_else(|| anyhow::anyhow!("Ingest a profile first"))?;
        let row =
            OpportunityRepo::get_by_id(self.db.pool(), &old.opportunity_id.to_string()).await?;
        let opp = OpportunityRepo::row_to_domain(&row)?;
        let contact = ContactRepo::for_opportunity(self.db.pool(), &row.id)
            .await?
            .into_iter()
            .find(|c| c.id == old.contact_id)
            .ok_or_else(|| anyhow::anyhow!("Draft contact missing"))?;
        let dossier = DossierRepo::get_by_opportunity(self.db.pool(), &row.id).await?;
        let drafter = self
            .drafter
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No drafting provider configured"))?;
        let mut generated = drafter
            .draft_and_verify(&opp, dossier.as_ref(), &contact, &profile, old.channel)
            .await?;
        if old
            .hook
            .as_deref()
            .is_some_and(|h| h.starts_with("Follow-up"))
        {
            generated.draft.hook = old.hook;
        }
        DraftRepo::replace_pending(self.db.pool(), draft_id, &generated.draft).await?;
        AuditRepo::log(
            self.db.pool(),
            "draft_regenerated",
            Some(&row.id),
            Some(&serde_json::json!({"previous_draft_id":draft_id,"draft_id":generated.draft.id})),
        )
        .await?;
        let claims = lookup_evidence_claims(&profile, &generated.draft.evidence_refs);
        self.send_review(
            &format!(
                "review:d:{}:{}:{}",
                generated.draft.id,
                generated.draft.review_card_token(self.dry_run),
                self.dry_run
            ),
            format_draft_approval_card(
                &generated.draft,
                &opp,
                &contact,
                &claims,
                &[],
                self.dry_run,
            ),
        )
        .await?;
        Ok(generated.draft.id.to_string())
    }

    /// Update a draft's body after user edit and re-send the approval card.
    pub async fn edit_draft(&self, draft_id: &str, new_body: &str) -> anyhow::Result<()> {
        let _action = self.action_lock.lock().await;
        anyhow::ensure!(
            !*self.stopping.borrow(),
            "Service is reloading or stopping; retry after it is ready"
        );
        let current = DraftRepo::get_by_id(self.db.pool(), draft_id).await?;
        anyhow::ensure!(
            !matches!(current.status, DraftStatus::Sent | DraftStatus::Skipped),
            "Only pending drafts can be edited"
        );
        DraftRepo::update_body_and_status(
            self.db.pool(),
            draft_id,
            None,
            new_body,
            DraftStatus::PendingApproval,
        )
        .await?;
        let draft = DraftRepo::get_by_id(self.db.pool(), draft_id).await?;
        let opp_row =
            OpportunityRepo::get_by_id(self.db.pool(), &draft.opportunity_id.to_string()).await?;
        let opp = OpportunityRepo::row_to_domain(&opp_row)?;
        let contacts =
            ContactRepo::for_opportunity(self.db.pool(), &draft.opportunity_id.to_string()).await?;
        let contact = contacts
            .into_iter()
            .find(|c| c.id == draft.contact_id)
            .unwrap_or_else(|| Contact::new("Contact"));
        let profile = ProfileRepo::load(self.db.pool())
            .await?
            .unwrap_or_else(|| UserProfile::new("Candidate", "candidate@example.com"));

        let _ = AuditRepo::log(
            self.db.pool(),
            "draft_edited",
            Some(&opp.id.to_string()),
            Some(&serde_json::json!({"draft_id": draft_id})),
        )
        .await;

        self.record_choice(
            draft_id,
            &draft.opportunity_id.to_string(),
            "edit",
            Some(new_body),
        )
        .await?;
        if self.channel.is_some() {
            let claims = lookup_evidence_claims(&profile, &draft.evidence_refs);
            let card =
                format_draft_approval_card(&draft, &opp, &contact, &claims, &[], self.dry_run);
            self.send_review(
                &format!(
                    "review:d:{}:{}:{}",
                    draft.id,
                    draft.review_card_token(self.dry_run),
                    self.dry_run
                ),
                card,
            )
            .await?;
        }
        Ok(())
    }

    /// Skip a pending draft and mark its opportunity skipped.
    pub async fn skip_draft(&self, draft_id: &str) -> anyhow::Result<()> {
        let draft = DraftRepo::get_by_id(self.db.pool(), draft_id).await?;
        anyhow::ensure!(
            draft.status != DraftStatus::Sent,
            "Cannot skip a sent draft"
        );
        self.record_choice(draft_id, &draft.opportunity_id.to_string(), "skip", None)
            .await?;
        DraftRepo::update_status(self.db.pool(), draft_id, DraftStatus::Skipped).await?;
        let _ = AuditRepo::log(
            self.db.pool(),
            "draft_skipped",
            Some(&draft.opportunity_id.to_string()),
            Some(&serde_json::json!({"draft_id": draft_id})),
        )
        .await;
        Ok(())
    }

    /// Handle inbound control, approval, edit, and Answer Bank replies from Telegram or TUI.
    pub async fn handle_inbound(&self, inbound: Inbound) {
        if *self.stopping.borrow() {
            return;
        }
        match inbound.kind {
            InboundKind::Pause => {
                self.set_paused(true).await;
                let _ = AuditRepo::log(self.db.pool(), "pipeline_paused", None, None).await;
                self.reply_status("Pipeline PAUSED. Send /resume to continue.")
                    .await;
            }
            InboundKind::Resume => {
                self.set_paused(false).await;
                let _ = AuditRepo::log(self.db.pool(), "pipeline_resumed", None, None).await;
                self.reply_status("Pipeline RESUMED.").await;
            }
            InboundKind::Approve => {
                if let Some(raw) = inbound.data.as_deref() {
                    if let Some(app_id) = raw.strip_prefix("approve_app:") {
                        match self
                            .approve_application(app_id.trim(), &inbound.from, "telegram")
                            .await
                        {
                            Ok(msg) => self.reply_status(&msg).await,
                            Err(e) => {
                                self.reply_status(&format!("Application approve failed: {}", e))
                                    .await
                            }
                        }
                    } else {
                        let data = raw.strip_prefix("approve:").unwrap_or(raw).trim();
                        let (draft_id, revision) = data
                            .split_once(':')
                            .map_or((data, None), |(id, revision)| (id, Some(revision)));
                        match self
                            .approve_draft_revision(
                                draft_id,
                                &inbound.from,
                                "telegram",
                                revision,
                                None,
                            )
                            .await
                        {
                            Ok(msg) => self.reply_status(&msg).await,
                            Err(e) => self.reply_status(&format!("Approve failed: {}", e)).await,
                        }
                    }
                }
            }
            InboundKind::Edit => {
                if let Some(raw) = inbound.data.as_deref() {
                    if let Some((draft_id, new_body)) = raw.split_once('\n') {
                        match self.edit_draft(draft_id.trim(), new_body.trim()).await {
                            Ok(()) => {}
                            Err(e) => self.reply_status(&format!("Edit failed: {}", e)).await,
                        }
                    }
                }
            }
            InboundKind::Skip => {
                if let Some(raw) = inbound.data.as_deref() {
                    if let Some(app_id) = raw.strip_prefix("skip_app:") {
                        match self.skip_application(app_id.trim()).await {
                            Ok(()) => self.reply_status("Application skipped.").await,
                            Err(e) => {
                                self.reply_status(&format!("Skip application failed: {}", e))
                                    .await
                            }
                        }
                    } else {
                        let draft_id = raw.strip_prefix("skip:").unwrap_or(raw).trim();
                        match self.skip_draft(draft_id).await {
                            Ok(()) => self.reply_status("Draft skipped.").await,
                            Err(e) => self.reply_status(&format!("Skip failed: {}", e)).await,
                        }
                    }
                }
            }
            InboundKind::Command(ref cmd) if cmd.starts_with("manual_dm:") => {
                if let Some(id) = cmd.strip_prefix("manual_dm:") {
                    match self.draft_handoff(id).await {
                        Ok(value) => self.reply_status(&format!("Send this reviewed message in the recipient's platform, then record delivery with CLI: get-hired drafts complete {} --receipt DELIVERY_NOTE\n{}", id, value)).await,
                        Err(error) => self.reply_status(&error.to_string()).await,
                    }
                }
            }
            InboundKind::Command(ref cmd) if cmd == "answer" => {
                if let Some(raw) = inbound.data.as_deref() {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
                        if let (Some(app_id), Some(q), Some(ans)) = (
                            v.get("app_id").and_then(|x| x.as_str()),
                            v.get("question_pattern").and_then(|x| x.as_str()),
                            v.get("answer").and_then(|x| x.as_str()),
                        ) {
                            let sens = v
                                .get("is_sensitive")
                                .and_then(|x| x.as_bool())
                                .unwrap_or(false);
                            match self
                                .answer_and_resume_application(app_id, q, ans, sens)
                                .await
                            {
                                Ok(()) => {
                                    self.reply_status(
                                        "Saved answer to Answer Bank & resumed application.",
                                    )
                                    .await
                                }
                                Err(e) => {
                                    self.reply_status(&format!("Answer resume error: {}", e))
                                        .await
                                }
                            }
                        }
                    }
                }
            }
            InboundKind::Command(ref cmd) if cmd.starts_with("complete_app:") => {
                if let Some(app_id) = cmd.strip_prefix("complete_app:") {
                    match self.mark_application_completed(app_id.trim()).await {
                        Ok(()) => self.reply_status("Application marked as submitted.").await,
                        Err(e) => self.reply_status(&format!("Complete failed: {}", e)).await,
                    }
                }
            }
            InboundKind::Command(ref cmd) if cmd == "status" => {
                let counts = OpportunityRepo::count_by_stage(self.db.pool())
                    .await
                    .unwrap_or_default();
                let summary_str = if counts.is_empty() {
                    "No opportunities yet.".to_string()
                } else {
                    counts
                        .into_iter()
                        .map(|(s, c)| format!("{}: {}", s, c))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let outreach = self.build_outreach_summary().await;
                self.reply_status(&format!(
                    "<b>Status</b> (paused={}, dry_run={})\n{}\nSent today: {} | Replies: {} | Pending drafts: {}",
                    self.is_paused(),
                    self.dry_run,
                    summary_str,
                    outreach.emails_sent_today,
                    outreach.total_replies,
                    outreach.pending_approvals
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
                    run_draft: false,
                    run_apply: false,
                    run_track: false,
                    send_digest: true,
                    ..Default::default()
                };
                let mut report = PipelineReport::default();
                self.stage_digest(&profile, &opts, &HashMap::new(), &mut report)
                    .await;
            }
            InboundKind::Command(ref cmd) if cmd == "run" => {
                let opts = RunOptions {
                    run_draft: self.drafter.is_some(),
                    run_apply: self.browser_driver.is_some(),
                    run_track: self.email_sender.is_some(),
                    ..Default::default()
                };
                if let Err(e) = self.run_once(&opts).await {
                    self.reply_status(&format!("Pipeline run failed: {}", e))
                        .await;
                }
            }
            _ => {}
        }
    }

    fn dispatch_coach_tips(&self, ev: &PipelineEvent) -> Result<Vec<String>, String> {
        let annotations = self.hooks.dispatch(ev)?;
        let mut suggestions = Vec::new();
        for ann in annotations {
            if let Some(arr) = ann.get("suggestions").and_then(|v| v.as_array()) {
                for item in arr.iter().filter_map(|x| x.as_str()) {
                    suggestions.push(item.to_string());
                }
            }
        }
        Ok(suggestions)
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

async fn select_contact_and_channel(
    db: &Database,
    contacts: &[Contact],
) -> Option<(Contact, MessageChannel)> {
    let mut ranked: Vec<&Contact> = contacts.iter().collect();
    ranked.sort_by_key(|c| !get_hired_outreach::dossier::has_email_provenance(c));
    for c in ranked {
        if let Some(ref email) = c.email {
            if !email.trim().is_empty()
                && !SentMessageRepo::has_contacted(db.pool(), &c.id.to_string(), email)
                    .await
                    .unwrap_or(false)
            {
                return Some((c.clone(), MessageChannel::Email));
            }
        }
    }
    for c in contacts {
        if c.linkedin.as_deref().is_some_and(|s| !s.trim().is_empty()) {
            return Some((c.clone(), MessageChannel::LinkedIn));
        }
        if c.twitter.as_deref().is_some_and(|s| !s.trim().is_empty()) {
            return Some((c.clone(), MessageChannel::Twitter));
        }
    }
    None
}

fn lookup_evidence_claims(profile: &UserProfile, refs: &[Id]) -> Vec<String> {
    refs.iter()
        .filter_map(|id| {
            profile
                .evidence_bank
                .entries
                .iter()
                .find(|e| e.id == *id)
                .map(|e| e.claim.clone())
        })
        .collect()
}

async fn is_retry_eligible(db: &Database, opp_id: &str, max_retries: i32) -> bool {
    match PipelineStateRepo::get(db.pool(), opp_id).await {
        Ok(Some(state)) => {
            let _ = max_retries; // Retries continue with capped backoff after transient outages.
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
    let next_count = prev.saturating_add(1);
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
    use get_hired_apply::{FormFieldSnapshot, MockBrowserDriver};
    use get_hired_channels::MockChannel;
    use get_hired_core::profile::Project;
    use get_hired_core::types::SourceKind;
    use get_hired_llm::faux::FauxProvider;
    use get_hired_outreach::MockEmailSender;
    use get_hired_sources::FauxSource;

    #[tokio::test]
    async fn observing_pause_and_quiescing_do_not_overwrite_durable_user_state() {
        let db = Database::in_memory().await.unwrap();
        let llm = Arc::new(FauxProvider::new());
        let pipeline = Pipeline::new(
            db.clone(),
            vec![],
            OpportunityScorer::new(llm.clone()),
            DossierResearcher::offline(llm).unwrap(),
            HookRegistry::new(),
            None,
            true,
        );
        pipeline.set_paused(true).await;
        pipeline.sync_pause_from_store().await.unwrap();
        assert!(pipeline.is_paused());
        get_hired_store::repos::LearningRepo::set_state(db.pool(), "service:paused", "false")
            .await
            .unwrap();
        pipeline.sync_pause_from_store().await.unwrap();
        assert!(!pipeline.is_paused());
        pipeline.quiesce().await;
        assert!(pipeline.is_paused());
        pipeline.sync_pause_from_store().await.unwrap();
        assert!(pipeline.is_paused());
        assert_eq!(
            get_hired_store::repos::LearningRepo::state(db.pool(), "service:paused")
                .await
                .unwrap()
                .as_deref(),
            Some("false")
        );
        assert!(pipeline.run_once(&RunOptions::default()).await.is_err());
        assert!(pipeline
            .approve_draft("missing", "test", "cli")
            .await
            .unwrap_err()
            .to_string()
            .contains("stopping"));
    }

    #[tokio::test]
    async fn learned_scores_respect_exclusions_and_disable_switch() {
        let db = Database::in_memory().await.unwrap();
        let mut profile = UserProfile::new("Ada", "ada@example.com");
        profile
            .preferences
            .excluded_companies
            .push("Excluded".into());
        ProfileRepo::save(db.pool(), &profile).await.unwrap();
        let llm = Arc::new(FauxProvider::new());
        let mut pipeline = Pipeline::new(
            db.clone(),
            vec![],
            OpportunityScorer::new(llm.clone()),
            DossierResearcher::offline(llm.clone()).unwrap(),
            HookRegistry::new(),
            None,
            true,
        );
        let opts = RunOptions {
            run_discover: false,
            run_score: true,
            run_research: false,
            send_digest: false,
            ..Default::default()
        };
        for (company, enabled, expected) in [
            ("Acme", true, 0.73),
            ("Excluded", true, 0.0),
            ("Disabled", false, 0.7),
        ] {
            let opp = Opportunity::new("Engineer", company, SourceKind::YcDirectory);
            OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
            get_hired_store::repos::LearningRepo::record(
                db.pool(),
                &profile.id.to_string(),
                &format!("explicit:{}", opp.id),
                &opp.id.to_string(),
                "prefer",
                None,
            )
            .await
            .unwrap();
            if company != "Excluded" {
                llm.queue_response(r#"{"score":0.7,"reasons":[]}"#);
            }
            pipeline.learning_enabled = enabled;
            let report = pipeline.run_once(&opts).await.unwrap();
            assert!(report.errors.is_empty(), "{:?}", report.errors);
            let row = OpportunityRepo::get_by_id(db.pool(), &opp.id.to_string())
                .await
                .unwrap();
            assert!((row.score.unwrap() - expected).abs() < 1e-9);
        }
        let before = get_hired_store::repos::LearningRepo::list(db.pool(), &profile.id.to_string())
            .await
            .unwrap()
            .len();
        pipeline
            .record_choice("ignored", "missing", "skip", None)
            .await
            .unwrap();
        assert_eq!(
            get_hired_store::repos::LearningRepo::list(db.pool(), &profile.id.to_string())
                .await
                .unwrap()
                .len(),
            before
        );
    }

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
        assert!(!sent[0].text.contains("RetailCorp"));
        assert!(sent[0].text.contains("Saw your W25 storage launch"));

        let report2 = pipeline.run_once(&RunOptions::default()).await.unwrap();
        assert_eq!(report2.discovered, 0);
        assert_eq!(report2.deduped_skipped, 3);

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

    #[tokio::test]
    async fn test_goal3_draft_approve_send_followup_and_reply_tracking() {
        let db = Database::in_memory().await.unwrap();

        let mut profile = UserProfile::new("Ada", "ada@example.com");
        profile.skills = vec!["Rust".to_string()];
        profile.projects.push(Project {
            name: "distributed-cache".to_string(),
            description: Some("Rust cache".to_string()),
            url: None,
            repo: None,
            tech_stack: vec!["Rust".to_string()],
            highlights: vec![],
        });
        profile.build_evidence_bank();
        let ev_id = profile.evidence_bank.entries[0].id;
        ProfileRepo::save(db.pool(), &profile).await.unwrap();
        get_hired_store::repos::EvidenceRepo::replace_bank(db.pool(), &profile.evidence_bank)
            .await
            .unwrap();

        let llm = Arc::new(FauxProvider::new());
        llm.queue_responses(vec![
            serde_json::json!({"score": 0.93, "reasons": ["Rust"]}).to_string(),
            serde_json::json!({"score": 0.88, "reasons": ["Distributed Rust"]}).to_string(),
            serde_json::json!({"score": 0.15, "reasons": ["Mismatch"]}).to_string(),
            serde_json::json!({
                "company_summary": "Storage",
                "tech_stack": ["Rust"],
                "hook": "Storage launch",
                "contacts": []
            })
            .to_string(),
            serde_json::json!({
                "company_summary": "Streaming",
                "tech_stack": ["Rust"],
                "hook": "10M events/day",
                "contacts": []
            })
            .to_string(),
            serde_json::json!({
                "subject": "PulseStream Rust pipeline",
                "body": "Hi Elena, loved your 10M events/day benchmark. I built distributed-cache in Rust and would love a quick chat.",
                "hook_used": "10M events/day",
                "evidence_ids": [ev_id.to_string()]
            })
            .to_string(),
            serde_json::json!({"verified": true, "issues": []}).to_string(),
        ]);

        let mock_ch = Arc::new(MockChannel::new());
        let mock_email = Arc::new(MockEmailSender::new());

        let pipeline = Pipeline::new(
            db.clone(),
            vec![Arc::new(FauxSource::new())],
            OpportunityScorer::new(llm.clone()),
            DossierResearcher::offline(llm.clone()).unwrap(),
            Pipeline::default_hooks(Some(profile.clone())),
            Some(mock_ch.clone()),
            false,
        )
        .with_outreach(
            MessageDrafter::new(llm.clone()),
            FollowupGenerator::new(llm.clone()),
            mock_email.clone(),
            Some("ada@example.com".to_string()),
            SafetyLimits {
                dry_run: false,
                ..Default::default()
            },
            vec!["hacker_news".to_string()],
        );

        let opts = RunOptions {
            run_draft: true,
            run_track: true,
            send_digest: false,
            ..Default::default()
        };

        let report = pipeline.run_once(&opts).await.unwrap();
        assert_eq!(report.drafts_generated, 1, "{:?}", report.errors);
        assert_eq!(report.auto_sent, 0);
        assert!(mock_email.sent_emails().is_empty());

        let cards = mock_ch.sent_messages();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].text.contains("Elena Vance"));
        let draft_id = cards[0].metadata.as_ref().unwrap()["draft_id"]
            .as_str()
            .unwrap()
            .to_string();

        let mut preview = get_hired_store::repos::ReviewRepo::drafts(db.pool(), 0)
            .await
            .unwrap()
            .remove(0);
        let address = preview.destination.take();
        assert!(pipeline.approve_reviewed_draft(&preview).await.is_err());
        preview.destination = address;
        preview.draft.body.push_str("edited");
        assert!(pipeline.approve_reviewed_draft(&preview).await.is_err());
        assert!(mock_email.sent_emails().is_empty());

        let approval = &cards[0].buttons[0].callback_data;
        assert!(approval.ends_with('l'));
        let simulated_approval = format!("{}d", approval.strip_suffix('l').unwrap());
        pipeline
            .handle_inbound(Inbound {
                kind: InboundKind::Approve,
                data: Some(simulated_approval),
                from: "telegram:1".to_string(),
            })
            .await;
        assert!(mock_email.sent_emails().is_empty());

        pipeline
            .handle_inbound(Inbound {
                kind: InboundKind::Approve,
                data: Some(approval.clone()),
                from: "telegram:1".to_string(),
            })
            .await;

        assert_eq!(mock_email.sent_emails().len(), 1);
        let feedback =
            get_hired_store::repos::LearningRepo::list(db.pool(), &profile.id.to_string())
                .await
                .unwrap();
        assert_eq!(feedback.len(), 1);
        assert_eq!(feedback[0].choice, "approve");
        assert_eq!(mock_email.sent_emails()[0].to, "elena@pulsestream.example");
        let mut dm = DraftRepo::get_by_id(db.pool(), &draft_id).await.unwrap();
        dm.id = Id::new();
        dm.channel = MessageChannel::LinkedIn;
        dm.status = DraftStatus::PendingApproval;
        DraftRepo::insert(db.pool(), &dm).await.unwrap();
        assert!(pipeline
            .approve_draft(&dm.id.to_string(), "user", "cli")
            .await
            .is_err());
        assert_eq!(
            DraftRepo::get_by_id(db.pool(), &dm.id.to_string())
                .await
                .unwrap()
                .status,
            DraftStatus::PendingApproval
        );
        assert_eq!(mock_email.sent_emails().len(), 1);

        let followups = FollowupRepo::recent(db.pool(), 10).await.unwrap();
        assert_eq!(followups.len(), 1);
        assert_eq!(followups[0].status, "scheduled");

        mock_email.simulate_reply("mock-thread-1", "Hi Ada, let's chat Thursday!");
        let track_opts = RunOptions {
            run_discover: false,
            run_score: false,
            run_research: false,
            run_draft: false,
            run_apply: false,
            run_track: true,
            send_digest: true,
            ..Default::default()
        };
        let track_report = pipeline.run_once(&track_opts).await.unwrap();
        assert_eq!(track_report.replies_detected, 1);

        let followups_after = FollowupRepo::recent(db.pool(), 10).await.unwrap();
        assert_eq!(followups_after[0].status, "cancelled");
        assert!(mock_ch
            .sent_messages()
            .iter()
            .any(|m| m.text.contains("Reply Detected!")));

        db.close().await;
    }

    #[tokio::test]
    async fn test_goal4_apply_question_answer_bank_screenshot_and_gated_submit() {
        let db = Database::in_memory().await.unwrap();
        let shot_dir = std::env::temp_dir().join(format!("gh_shots_{}", Id::new()));

        let mut profile = UserProfile::new("Ada Lovelace", "ada@example.com");
        profile.skills = vec!["Rust".to_string()];
        profile.linkedin = Some("https://linkedin.com/in/ada".to_string());
        profile.build_evidence_bank();
        ProfileRepo::save(db.pool(), &profile).await.unwrap();

        let mut gh_opp =
            Opportunity::new("Rust Systems Engineer", "Stripe", SourceKind::Greenhouse);
        gh_opp.url = Some("https://boards.greenhouse.io/stripe/jobs/999".to_string());
        gh_opp.stage = OpportunityStage::Researched;
        gh_opp.score = Some(0.95);
        OpportunityRepo::insert(db.pool(), &gh_opp).await.unwrap();

        let mock_driver = Arc::new(MockBrowserDriver::new());
        // Snapshot includes a sensitive question ("work authorization")
        let mut snap = MockBrowserDriver::default_snapshot_for_url(gh_opp.url.as_deref().unwrap());
        snap.fields.push(FormFieldSnapshot {
            selector: "#work_auth".to_string(),
            label: "Are you authorized to work in the US?".to_string(),
            name: Some("work_auth".to_string()),
            field_type: "select".to_string(),
            required: true,
            options: vec!["Yes".to_string(), "No".to_string()],
            current_value: None,
        });
        mock_driver.queue_snapshot(snap.clone());
        mock_driver.queue_snapshot(snap);

        let llm = Arc::new(FauxProvider::new());
        let mock_ch = Arc::new(MockChannel::new());
        let mock_email = Arc::new(MockEmailSender::new());

        let pipeline = Pipeline::new(
            db.clone(),
            vec![],
            OpportunityScorer::new(llm.clone()),
            DossierResearcher::offline(llm.clone()).unwrap(),
            Pipeline::default_hooks(Some(profile)),
            Some(mock_ch.clone()),
            false,
        )
        .with_outreach(
            MessageDrafter::new(llm.clone()),
            FollowupGenerator::new(llm.clone()),
            mock_email,
            Some("ada@example.com".to_string()),
            SafetyLimits {
                dry_run: false,
                ..Default::default()
            },
            vec!["greenhouse".to_string()],
        )
        .with_apply(
            mock_driver.clone(),
            llm,
            shot_dir.to_string_lossy().to_string(),
        );

        let opts = RunOptions {
            run_discover: false,
            run_score: false,
            run_research: false,
            run_draft: false,
            run_apply: true,
            run_track: false,
            send_digest: false,
            ..Default::default()
        };

        // Pass 1: sensitive question missing -> pauses and asks on Telegram
        let r1 = pipeline.run_once(&opts).await.unwrap();
        assert_eq!(r1.questions_asked, 1);
        assert_eq!(r1.applications_filled, 0);

        let msgs1 = mock_ch.sent_messages();
        let app_id = msgs1[0].metadata.as_ref().unwrap()["pending_question_app_id"]
            .as_str()
            .unwrap()
            .to_string();

        // User answers once on Telegram -> saved to answer_bank -> auto-resumes filling & sends screenshot approval card!
        pipeline
            .handle_inbound(Inbound {
                kind: InboundKind::Command("answer".to_string()),
                data: Some(
                    serde_json::json!({
                        "app_id": app_id,
                        "question_pattern": "Are you authorized to work in the US?",
                        "answer": "Yes",
                        "is_sensitive": true,
                    })
                    .to_string(),
                ),
                from: "telegram:1".to_string(),
            })
            .await;

        assert_eq!(AnswerBankRepo::all(db.pool()).await.unwrap().len(), 1);
        let filled_app = ApplicationRepo::get_by_id(db.pool(), &app_id)
            .await
            .unwrap();
        assert_eq!(filled_app.status, ApplicationStatus::PendingApproval);
        let shot = filled_app.screenshot_path.as_deref().unwrap();
        assert!(std::path::Path::new(shot).exists());

        let mut preview = get_hired_store::repos::ReviewRepo::applications(db.pool(), 0)
            .await
            .unwrap()
            .remove(0);
        preview.application.form_data = Some("{}".into());
        assert!(pipeline
            .approve_reviewed_application(&preview)
            .await
            .is_err());

        // Nothing submitted yet before explicit approval!
        assert!(mock_driver.submitted_selectors().is_empty());

        // User taps "Approve & Submit" on Telegram -> submits via ApprovalGate
        pipeline
            .handle_inbound(Inbound {
                kind: InboundKind::Approve,
                data: Some(format!("approve_app:{}", app_id)),
                from: "telegram:1".to_string(),
            })
            .await;

        assert_eq!(
            mock_driver.submitted_selectors(),
            vec!["#submit_app".to_string()]
        );
        let final_app = ApplicationRepo::get_by_id(db.pool(), &app_id)
            .await
            .unwrap();
        assert_eq!(final_app.status, ApplicationStatus::Submitted);
        assert!(pipeline.mark_application_completed(&app_id).await.is_err());

        let mut challenged = filled_app.clone();
        challenged.id = Id::new();
        let id = challenged.id.to_string();
        ApplicationRepo::save(db.pool(), &challenged).await.unwrap();
        mock_driver.set_captcha_on_submit(true);
        let error = pipeline
            .approve_application(&id, "tester", "cli")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("CAPTCHA"), "{error}");
        let paused = ApplicationRepo::get_by_id(db.pool(), &id).await.unwrap();
        assert_eq!(paused.status, ApplicationStatus::Filling);
        let fields = paused.form_data.unwrap();
        assert_eq!(fields["__captcha"], true);
        assert_eq!(
            fields["__apply_url"],
            filled_app.form_data.unwrap()["__apply_url"]
        );
        assert!(pipeline
            .approve_application(&id, "tester", "cli")
            .await
            .is_err());
        assert_eq!(mock_driver.submitted_selectors().len(), 2);
        pipeline.mark_application_completed(&id).await.unwrap();
        assert!(get_hired_store::repos::ActionRepo::pending(db.pool())
            .await
            .unwrap()
            .is_empty());

        let _ = std::fs::remove_dir_all(shot_dir);
        db.close().await;
    }
}
