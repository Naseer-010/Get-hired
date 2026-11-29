//! Durable state-machine pipeline engine for Discovery, Scoring, Dossier Research,
//! Drafting + Verification, Approval Gate, Gmail Sending, Reply Tracking, and Follow-ups.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{error, info, instrument, warn};

use get_hired_channels::{
    format_digest_with_status, format_draft_approval_card, format_reply_alert, DigestItem,
    OutreachStatusSummary,
};
use get_hired_core::approval::{ApprovalDecision, ApprovalGate};
use get_hired_core::events::{EventKind, PipelineEvent};
use get_hired_core::profile::UserProfile;
use get_hired_core::traits::{
    Channel, Inbound, InboundKind, Outbound, OutboundKind, Source, SourceContext,
};
use get_hired_core::types::{
    Contact, Draft, DraftStatus, Id, MessageChannel, Opportunity, OpportunityStage, SafetyLimits,
};
use get_hired_outreach::{
    DossierResearcher, EmailPayload, EmailSender, FollowupGenerator, HookRegistry, MessageDrafter,
    OpportunityScorer, SelectionCoachHook,
};
use get_hired_store::repos::{
    AuditRepo, ContactRepo, DailyStatsRepo, DossierRepo, DraftRepo, FollowupRepo, OpportunityRepo,
    PipelineStateRepo, ProfileRepo, SentMessageRepo,
};
use get_hired_store::Database;

/// Options controlling a single pipeline pass.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub run_discover: bool,
    pub run_score: bool,
    pub run_research: bool,
    pub run_draft: bool,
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
    pub replies_detected: usize,
    pub followups_prepared: usize,
    pub digest_items_sent: usize,
    pub errors: Vec<String>,
}

/// Orchestrates sources, scoring, dossier synthesis, drafting, approval gate,
/// Gmail delivery, reply tracking, follow-ups, and Telegram notifications.
pub struct Pipeline {
    db: Database,
    sources: Vec<Arc<dyn Source>>,
    scorer: OpportunityScorer,
    researcher: DossierResearcher,
    drafter: Option<MessageDrafter>,
    followup_gen: Option<FollowupGenerator>,
    email_sender: Option<Arc<dyn EmailSender>>,
    sender_email: Option<String>,
    hooks: HookRegistry,
    channel: Option<Arc<dyn Channel>>,
    approval_gate: Arc<RwLock<ApprovalGate>>,
    safety: SafetyLimits,
    auto_approve_sources: HashSet<String>,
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
            drafter: None,
            followup_gen: None,
            email_sender: None,
            sender_email: None,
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
            max_retries: 3,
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
        auto_approve_sources: Vec<String>,
    ) -> Self {
        let mut gate = ApprovalGate::new(self.dry_run);
        for src in &auto_approve_sources {
            gate.allow_auto_source(src);
        }
        self.drafter = Some(drafter);
        self.followup_gen = Some(followup_gen);
        self.email_sender = Some(email_sender);
        self.sender_email = sender_email;
        self.safety = safety;
        self.auto_approve_sources = auto_approve_sources.into_iter().collect();
        self.approval_gate = Arc::new(RwLock::new(gate));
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

    pub async fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
        self.approval_gate.write().await.set_paused(paused);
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
            warn!("No ingested user profile found; using empty fallback profile");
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

        if opts.run_draft {
            self.stage_draft(&profile, opts, &mut report).await;
        }

        if opts.run_track {
            self.stage_track_and_followup(&profile, &mut report).await;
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

        let rows = match OpportunityRepo::by_stage_limit(
            self.db.pool(),
            OpportunityStage::Researched,
            opts.limit as i64,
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

            // Skip if already drafted
            if let Ok(existing) = DraftRepo::for_opportunity(self.db.pool(), &opp_id).await {
                if !existing.is_empty() {
                    continue;
                }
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
                    } else if let Some(ref ch) = self.channel {
                        let evidence_claims = lookup_evidence_claims(profile, &draft.evidence_refs);
                        let card = format_draft_approval_card(
                            &draft,
                            &opp,
                            &contact,
                            &evidence_claims,
                            &coach_tips,
                            self.dry_run,
                        );
                        if let Err(e) = ch.send(card).await {
                            report
                                .errors
                                .push(format!("Send approval card error: {}", e));
                        }
                    }
                }
                Err(e) => {
                    report
                        .errors
                        .push(format!("Draft failed for {}: {}", opp.company, e));
                }
            }
        }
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
            let Some(contact) = contacts
                .into_iter()
                .find(|c| c.id == orig_draft.contact_id)
            else {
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

                        if let Some(ref ch) = self.channel {
                            let claims =
                                lookup_evidence_claims(profile, &fu_draft.evidence_refs);
                            let card = format_draft_approval_card(
                                &fu_draft,
                                &opp,
                                &contact,
                                &claims,
                                &[format!("Follow-up #{} of {}", fu.followup_number, self.safety.max_followups)],
                                self.dry_run,
                            );
                            let _ = ch.send(card).await;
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
        let pending_approvals = DraftRepo::by_status(self.db.pool(), DraftStatus::PendingApproval, 100)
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
        let draft = DraftRepo::get_by_id(self.db.pool(), draft_id).await?;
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
        let profile = ProfileRepo::load(self.db.pool())
            .await?
            .unwrap_or_else(|| UserProfile::new("Candidate", "candidate@example.com"));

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
            "Approved & processed {:?} draft for {} ({})",
            draft.channel, contact.name, opp.company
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
            let to_email = contact.email.as_deref().ok_or_else(|| {
                anyhow::anyhow!("Contact '{}' has no email address", contact.name)
            })?;

            // Look for an existing thread if this draft is a follow-up
            let is_followup = draft
                .hook
                .as_deref()
                .map(|h| h.starts_with("Follow-up"))
                .unwrap_or(false);
            let existing_thread = if is_followup {
                SentMessageRepo::recent(self.db.pool(), 200)
                    .await?
                    .into_iter()
                    .find(|m| m.opportunity_id == opp_id_str && m.contact_id == contact_id_str)
                    .and_then(|m| m.gmail_thread_id)
            } else {
                None
            };

            // Enforce no repeat cold contact to the same person
            if existing_thread.is_none()
                && SentMessageRepo::has_contacted(self.db.pool(), &contact_id_str, to_email)
                    .await?
            {
                anyhow::bail!(
                    "Refusing repeat cold contact to {} ({})",
                    contact.name,
                    to_email
                );
            }

            // Enforce daily email cap
            if !self.dry_run {
                let sent_today =
                    DailyStatsRepo::get_today(self.db.pool(), "emails_sent").await?;
                if sent_today >= self.safety.daily_email_cap as i64 {
                    anyhow::bail!(
                        "Daily email cap ({}) reached; try again tomorrow",
                        self.safety.daily_email_cap
                    );
                }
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

            // Mint Approved<EmailPayload> via ApprovalGate (respects /pause kill switch)
            let approved = self.approval_gate.read().await.mint(payload, decision)?;
            let receipt = sender.send_email(approved).await?;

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

            // Schedule follow-up if under max_followups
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
                    SentMessageRepo::recent(self.db.pool(), 200)
                        .await?
                        .into_iter()
                        .find(|m| m.opportunity_id == opp_id_str && m.contact_id == contact_id_str)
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
            // Copy-paste DM channels (LinkedIn / X): verify gate isn't paused and mark Sent
            let _approved = self.approval_gate.read().await.mint((), decision)?;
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

    /// Update a draft's body after user edit and re-send the approval card.
    pub async fn edit_draft(&self, draft_id: &str, new_body: &str) -> anyhow::Result<()> {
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

        if let Some(ref ch) = self.channel {
            let claims = lookup_evidence_claims(&profile, &draft.evidence_refs);
            let card = format_draft_approval_card(
                &draft,
                &opp,
                &contact,
                &claims,
                &[],
                self.dry_run,
            );
            ch.send(card).await?;
        }
        Ok(())
    }

    /// Skip a pending draft and mark its opportunity skipped.
    pub async fn skip_draft(&self, draft_id: &str) -> anyhow::Result<()> {
        let draft = DraftRepo::get_by_id(self.db.pool(), draft_id).await?;
        DraftRepo::update_status(self.db.pool(), draft_id, DraftStatus::Skipped).await?;
        OpportunityRepo::update_stage(
            self.db.pool(),
            &draft.opportunity_id.to_string(),
            OpportunityStage::Skipped,
        )
        .await?;
        let _ = AuditRepo::log(
            self.db.pool(),
            "draft_skipped",
            Some(&draft.opportunity_id.to_string()),
            Some(&serde_json::json!({"draft_id": draft_id})),
        )
        .await;
        Ok(())
    }

    /// Handle inbound control and approval messages arriving from Telegram or TUI.
    pub async fn handle_inbound(&self, inbound: Inbound) {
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
                    let draft_id = raw.strip_prefix("approve:").unwrap_or(raw).trim();
                    match self.approve_draft(draft_id, &inbound.from, "telegram").await {
                        Ok(msg) => self.reply_status(&msg).await,
                        Err(e) => self.reply_status(&format!("Approve failed: {}", e)).await,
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
                    let draft_id = raw.strip_prefix("skip:").unwrap_or(raw).trim();
                    match self.skip_draft(draft_id).await {
                        Ok(()) => self.reply_status("Draft skipped.").await,
                        Err(e) => self.reply_status(&format!("Skip failed: {}", e)).await,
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
    // Prefer email contacts we haven't contacted before
    for c in contacts {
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
    // Fall back to copy-paste DM contacts (LinkedIn / X)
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
    use get_hired_outreach::MockEmailSender;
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

        let llm = Arc::new(FauxProvider::new());
        // Queue: 3 scores + 2 dossiers + 1 email draft + 1 verifier pass
        // Note: HyperionDB has no email/linkedin/twitter contact in FauxSource,
        // while PulseStream has Elena Vance (elena@pulsestream.example).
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
            false, // live mode to exercise MockEmailSender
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
            vec![],
        );

        let opts = RunOptions {
            run_draft: true,
            run_track: true,
            send_digest: false,
            ..Default::default()
        };

        let report = pipeline.run_once(&opts).await.unwrap();
        assert_eq!(report.drafts_generated, 1);

        // Approval card sent to Telegram mock channel
        let cards = mock_ch.sent_messages();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].text.contains("Elena Vance"));
        let draft_id = cards[0].metadata.as_ref().unwrap()["draft_id"]
            .as_str()
            .unwrap()
            .to_string();

        // Approve via Telegram inbound callback
        pipeline
            .handle_inbound(Inbound {
                kind: InboundKind::Approve,
                data: Some(format!("approve:{}", draft_id)),
                from: "telegram:1".to_string(),
            })
            .await;

        assert_eq!(mock_email.sent_emails().len(), 1);
        assert_eq!(mock_email.sent_emails()[0].to, "elena@pulsestream.example");

        // Verify follow-up #1 was scheduled
        let followups = FollowupRepo::recent(db.pool(), 10).await.unwrap();
        assert_eq!(followups.len(), 1);
        assert_eq!(followups[0].status, "scheduled");

        // Simulate founder reply on mock-thread-1
        mock_email.simulate_reply("mock-thread-1", "Hi Ada, let's chat Thursday!");
        let track_opts = RunOptions {
            run_discover: false,
            run_score: false,
            run_research: false,
            run_draft: false,
            run_track: true,
            send_digest: true,
            ..Default::default()
        };
        let track_report = pipeline.run_once(&track_opts).await.unwrap();
        assert_eq!(track_report.replies_detected, 1);

        // Follow-up should now be cancelled and reply surfaced in digest
        let followups_after = FollowupRepo::recent(db.pool(), 10).await.unwrap();
        assert_eq!(followups_after[0].status, "cancelled");
        assert!(mock_ch
            .sent_messages()
            .iter()
            .any(|m| m.text.contains("Reply Detected!")));

        db.close().await;
    }
}
