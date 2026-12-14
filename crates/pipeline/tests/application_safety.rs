//! Public-API workflow regressions, independent of the pipeline's internal tests.
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use async_trait::async_trait;
use chrono::Utc;
use get_hired_apply::{
    BrowserDriver, FillAction, FillOutcome, MockBrowserDriver, PageSnapshot, SubmitOutcome,
};
use get_hired_core::{
    profile::UserProfile,
    types::{
        ApplicationStatus, Contact, Draft, DraftStatus, Id, MessageChannel, Opportunity,
        OpportunityStage, SourceKind,
    },
};
use get_hired_llm::faux::FauxProvider;
use get_hired_outreach::{DossierResearcher, OpportunityScorer};
use get_hired_pipeline::{Pipeline, RunOptions};
use get_hired_store::{
    repos::{
        ActionRepo, ApplicationRepo, ContactRepo, DailyStatsRepo, DraftRepo, OpportunityRepo,
        ProfileRepo,
    },
    Database,
};

#[derive(Default)]
struct ControlledBrowser {
    inner: MockBrowserDriver,
    fill_errors: bool,
    unconfirmed: bool,
    clicks: AtomicUsize,
    open_failures: AtomicUsize,
}
#[async_trait]
impl BrowserDriver for ControlledBrowser {
    async fn open_and_snapshot(
        &self,
        url: &str,
        dir: &str,
        id: &str,
    ) -> anyhow::Result<PageSnapshot> {
        if self
            .open_failures
            .compare_exchange(1, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            anyhow::bail!("Transient browser startup failure");
        }
        self.inner.open_and_snapshot(url, dir, id).await
    }
    async fn fill_form(
        &self,
        actions: &[FillAction],
        dir: &str,
        id: &str,
    ) -> anyhow::Result<FillOutcome> {
        let mut result = self.inner.fill_form(actions, dir, id).await?;
        if self.fill_errors {
            result.errors.push("Required phone field is empty".into());
            result.review_token = None;
        }
        Ok(result)
    }
    async fn submit_form(
        &self,
        selector: &str,
        dir: &str,
        id: &str,
    ) -> anyhow::Result<SubmitOutcome> {
        self.clicks.fetch_add(1, Ordering::SeqCst);
        let mut result = self.inner.submit_form(selector, dir, id).await?;
        if self.unconfirmed {
            result.submitted = false;
            result.confirmation_text = Some("No recognized ATS confirmation was displayed".into());
        }
        Ok(result)
    }
    async fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }
}
struct Fixture {
    db: Database,
    pipeline: Pipeline,
    driver: Arc<ControlledBrowser>,
    opp: Opportunity,
    dir: String,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
impl Fixture {
    async fn new(
        dry_run: bool,
        fill_errors: bool,
        unconfirmed: bool,
        stage: OpportunityStage,
    ) -> Self {
        let db = Database::in_memory().await.unwrap();
        let profile = UserProfile::new("Ada Lovelace", "ada@example.com");
        ProfileRepo::save(db.pool(), &profile).await.unwrap();
        let mut opp = Opportunity::new("Systems Engineer", "Example ATS", SourceKind::Greenhouse);
        opp.url = Some("https://boards.greenhouse.io/example/jobs/123".into());
        opp.score = Some(0.95);
        opp.stage = stage;
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
        let driver = Arc::new(ControlledBrowser {
            fill_errors,
            unconfirmed,
            ..Default::default()
        });
        let llm = Arc::new(FauxProvider::new());
        let dir = std::env::temp_dir()
            .join(format!("application_safety_{}", Id::new()))
            .to_string_lossy()
            .into_owned();
        let pipeline = Pipeline::new(
            db.clone(),
            vec![],
            OpportunityScorer::new(llm.clone()),
            DossierResearcher::offline(llm.clone()).unwrap(),
            Pipeline::default_hooks(Some(profile)),
            None,
            dry_run,
        )
        .with_apply(driver.clone(), llm, dir.clone());
        Self {
            db,
            pipeline,
            driver,
            opp,
            dir,
        }
    }
    async fn fill(&self) -> get_hired_pipeline::PipelineReport {
        self.pipeline
            .run_once(&RunOptions {
                run_discover: false,
                run_score: false,
                run_research: false,
                run_draft: false,
                run_apply: true,
                run_track: false,
                send_digest: false,
                ..Default::default()
            })
            .await
            .unwrap()
    }
    async fn applications(&self) -> Vec<get_hired_core::types::Application> {
        ApplicationRepo::for_opportunity(self.db.pool(), &self.opp.id.to_string())
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn pending_outreach_does_not_hide_application_or_get_skipped_with_it() {
    let fixture = Fixture::new(true, false, false, OpportunityStage::PendingApproval).await;
    let contact = Contact::new("Hiring Manager");
    ContactRepo::upsert(fixture.db.pool(), &contact)
        .await
        .unwrap();
    let draft = Draft {
        id: Id::new(),
        opportunity_id: fixture.opp.id,
        contact_id: contact.id,
        channel: MessageChannel::Email,
        subject: Some("Interest".into()),
        body: "Candidate-reviewed outreach".into(),
        evidence_refs: vec![],
        hook: None,
        status: DraftStatus::PendingApproval,
        created_at: Utc::now(),
    };
    DraftRepo::insert(fixture.db.pool(), &draft).await.unwrap();
    let report = fixture.fill().await;
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.applications_filled, 1);
    let app = fixture.applications().await.remove(0);
    fixture
        .pipeline
        .skip_application(&app.id.to_string())
        .await
        .unwrap();
    assert_eq!(
        DraftRepo::get_by_id(fixture.db.pool(), &draft.id.to_string())
            .await
            .unwrap()
            .status,
        DraftStatus::PendingApproval
    );
    let opportunity = OpportunityRepo::get_by_id(fixture.db.pool(), &fixture.opp.id.to_string())
        .await
        .unwrap();
    assert_ne!(opportunity.stage, "skipped");
}

#[tokio::test]
async fn dry_run_approval_keeps_application_pending_and_never_clicks() {
    let fixture = Fixture::new(true, false, false, OpportunityStage::Researched).await;
    assert_eq!(fixture.fill().await.applications_filled, 1);
    let app = fixture.applications().await.remove(0);
    let response = fixture
        .pipeline
        .approve_application(&app.id.to_string(), "user", "cli")
        .await
        .unwrap();
    assert!(response.contains("Simulated"));
    assert_eq!(fixture.driver.clicks.load(Ordering::SeqCst), 0);
    let saved = fixture.applications().await.remove(0);
    assert_eq!(saved.status, ApplicationStatus::PendingApproval);
    assert!(saved.submitted_at.is_none());
    assert!(
        ActionRepo::get(fixture.db.pool(), &format!("app:{}", app.id))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        DailyStatsRepo::get_today(fixture.db.pool(), "applications_submitted")
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn incomplete_fill_is_saved_as_failed_and_cannot_be_approved() {
    let fixture = Fixture::new(false, true, false, OpportunityStage::Researched).await;
    let report = fixture.fill().await;
    assert_eq!(report.applications_filled, 0);
    assert!(report.errors.iter().any(|s| s.contains("Incomplete form")));
    let app = fixture.applications().await.remove(0);
    assert_eq!(app.status, ApplicationStatus::Failed);
    assert!(fixture
        .pipeline
        .approve_application(&app.id.to_string(), "user", "cli")
        .await
        .is_err());
    assert_eq!(fixture.driver.clicks.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn unconfirmed_submit_preserves_pending_status_and_durable_intent() {
    let fixture = Fixture::new(false, false, true, OpportunityStage::Researched).await;
    assert_eq!(fixture.fill().await.applications_filled, 1);
    let app = fixture.applications().await.remove(0);
    let error = fixture
        .pipeline
        .approve_application(&app.id.to_string(), "user", "cli")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("not confirmed"));
    let saved = fixture.applications().await.remove(0);
    assert_eq!(saved.status, ApplicationStatus::PendingApproval);
    assert!(saved.submitted_at.is_none());
    assert_eq!(fixture.driver.clicks.load(Ordering::SeqCst), 1);
    let action = ActionRepo::get(fixture.db.pool(), &format!("app:{}", app.id))
        .await
        .unwrap()
        .unwrap();
    assert!(action.receipt.is_none());
    assert_eq!(
        DailyStatsRepo::get_today(fixture.db.pool(), "applications_submitted")
            .await
            .unwrap(),
        0
    );
    assert!(
        fixture
            .pipeline
            .prepare_application(&app.id.to_string())
            .await
            .is_err(),
        "Unknown external effects must be reconciled before rebuilding"
    );
}

#[tokio::test]
async fn reprepare_invalidates_old_approval_card_with_a_new_application_id() {
    let fixture = Fixture::new(false, false, false, OpportunityStage::Researched).await;
    assert_eq!(fixture.fill().await.applications_filled, 1);
    let old = fixture.applications().await.remove(0);
    let report = fixture
        .pipeline
        .prepare_application(&old.id.to_string())
        .await
        .unwrap();
    assert_eq!(report.applications_filled, 1);
    let apps = fixture.applications().await;
    assert_eq!(apps.len(), 2);
    assert!(apps
        .iter()
        .any(|a| a.id == old.id && a.status == ApplicationStatus::Skipped));
    let new = apps.iter().find(|a| a.id != old.id).unwrap();
    assert_eq!(new.status, ApplicationStatus::PendingApproval);
    fixture
        .pipeline
        .approve_application(&old.id.to_string(), "user", "telegram")
        .await
        .unwrap();
    assert_eq!(
        fixture.driver.clicks.load(Ordering::SeqCst),
        0,
        "Old card must never submit a replacement form"
    );
}

#[tokio::test]
async fn transient_reprepare_failure_leaves_an_application_available_for_recovery() {
    let fixture = Fixture::new(false, false, false, OpportunityStage::Researched).await;
    assert_eq!(fixture.fill().await.applications_filled, 1);
    let original = fixture.applications().await.remove(0);
    fixture.driver.open_failures.store(1, Ordering::SeqCst);
    assert!(fixture
        .pipeline
        .prepare_application(&original.id.to_string())
        .await
        .is_err());
    let apps = fixture.applications().await;
    let recoverable=apps.iter().find(|app| !matches!(app.status,ApplicationStatus::Submitted|ApplicationStatus::Skipped))
        .expect("A transient failure must not strand an opportunity behind only skipped application records");
    let report = fixture
        .pipeline
        .prepare_application(&recoverable.id.to_string())
        .await
        .unwrap();
    assert_eq!(report.applications_filled, 1);
    assert_eq!(fixture.driver.clicks.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn applications_require_an_ingested_identity_instead_of_a_placeholder() {
    let db = Database::in_memory().await.unwrap();
    let llm = Arc::new(FauxProvider::new());
    let pipeline = Pipeline::new(
        db,
        vec![],
        OpportunityScorer::new(llm.clone()),
        DossierResearcher::offline(llm.clone()).unwrap(),
        Pipeline::default_hooks(None),
        None,
        true,
    )
    .with_apply(
        Arc::new(ControlledBrowser::default()),
        llm,
        std::env::temp_dir().to_string_lossy().into_owned(),
    );
    let result = pipeline
        .run_once(&RunOptions {
            run_discover: false,
            run_score: false,
            run_research: false,
            run_draft: false,
            run_apply: true,
            run_track: false,
            send_digest: false,
            ..Default::default()
        })
        .await;
    assert!(
        result.is_err(),
        "Application preparation must require a user identity"
    );
    assert!(result
        .unwrap_err()
        .to_string()
        .to_lowercase()
        .contains("profile"));
}

#[tokio::test]
async fn stale_draft_card_cannot_send_an_edited_message_but_current_card_can() {
    use get_hired_channels::MockChannel;
    use get_hired_core::{
        traits::{Inbound, InboundKind},
        types::SafetyLimits,
    };
    use get_hired_outreach::{FollowupGenerator, MessageDrafter, MockEmailSender};
    let fixture = Fixture::new(false, false, false, OpportunityStage::Researched).await;
    let llm = Arc::new(FauxProvider::new());
    let sender = Arc::new(MockEmailSender::new());
    let channel = Arc::new(MockChannel::new());
    let pipeline = Pipeline::new(
        fixture.db.clone(),
        vec![],
        OpportunityScorer::new(llm.clone()),
        DossierResearcher::offline(llm.clone()).unwrap(),
        Pipeline::default_hooks(None),
        Some(channel.clone()),
        false,
    )
    .with_outreach(
        MessageDrafter::new(llm.clone()),
        FollowupGenerator::new(llm),
        sender.clone(),
        Some("ada@example.com".into()),
        SafetyLimits {
            dry_run: false,
            ..Default::default()
        },
        vec![],
    );
    let mut contact = Contact::new("Hiring Manager");
    contact.email = Some("hiring@example.com".into());
    ContactRepo::upsert(fixture.db.pool(), &contact)
        .await
        .unwrap();
    ContactRepo::link_to_opportunity(
        fixture.db.pool(),
        &fixture.opp.id.to_string(),
        &contact.id.to_string(),
    )
    .await
    .unwrap();
    let draft = Draft {
        id: Id::new(),
        opportunity_id: fixture.opp.id,
        contact_id: contact.id,
        channel: MessageChannel::Email,
        subject: Some("Interest".into()),
        body: "I build Rust tools.".into(),
        evidence_refs: vec![],
        hook: None,
        status: DraftStatus::PendingApproval,
        created_at: Utc::now(),
    };
    let old_revision = draft.review_card_token(false);
    DraftRepo::insert(fixture.db.pool(), &draft).await.unwrap();
    pipeline
        .edit_draft(
            &draft.id.to_string(),
            "I build Rust tools and would like to discuss this role.",
        )
        .await
        .unwrap();
    pipeline
        .handle_inbound(Inbound {
            kind: InboundKind::Approve,
            data: Some(format!("approve:{}:{}", draft.id, old_revision)),
            from: "telegram:1".into(),
        })
        .await;
    assert!(
        sender.sent_emails().is_empty(),
        "Stale approval must not send the replacement text"
    );
    assert!(channel
        .sent_messages()
        .iter()
        .any(|message| message.text.contains("stale")));
    let current = DraftRepo::get_by_id(fixture.db.pool(), &draft.id.to_string())
        .await
        .unwrap();
    assert_eq!(current.status, DraftStatus::PendingApproval);
    assert_ne!(old_revision, current.review_card_token(false));
    pipeline
        .handle_inbound(Inbound {
            kind: InboundKind::Approve,
            data: Some(format!(
                "approve:{}:{}",
                current.id,
                current.review_card_token(false)
            )),
            from: "telegram:1".into(),
        })
        .await;
    assert_eq!(sender.sent_emails().len(), 1);
    assert_eq!(sender.sent_emails()[0].body, current.body);
}

#[derive(Default)]
struct RecoveringChannel {
    inner: get_hired_channels::MockChannel,
    failures: AtomicUsize,
}
#[async_trait]
impl get_hired_core::traits::Channel for RecoveringChannel {
    async fn send(&self, message: get_hired_core::traits::Outbound) -> anyhow::Result<()> {
        if self
            .failures
            .compare_exchange(1, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            anyhow::bail!("Simulated temporary channel outage");
        }
        get_hired_core::traits::Channel::send(&self.inner, message).await
    }
    fn events(
        &self,
    ) -> std::pin::Pin<Box<dyn futures::Stream<Item = get_hired_core::traits::Inbound> + Send>>
    {
        get_hired_core::traits::Channel::events(&self.inner)
    }
}
fn notification_pipeline(db: &Database, channel: Arc<RecoveringChannel>) -> Pipeline {
    let llm = Arc::new(FauxProvider::new());
    Pipeline::new(
        db.clone(),
        vec![],
        OpportunityScorer::new(llm.clone()),
        DossierResearcher::offline(llm).unwrap(),
        Pipeline::default_hooks(None),
        Some(channel),
        true,
    )
}
fn notification_only() -> RunOptions {
    RunOptions {
        run_discover: false,
        run_score: false,
        run_research: false,
        run_draft: false,
        run_apply: false,
        run_track: false,
        send_digest: false,
        ..Default::default()
    }
}
async fn paused_application(
    fixture: &Fixture,
    status: ApplicationStatus,
    metadata: serde_json::Value,
) -> get_hired_core::types::Application {
    let application = get_hired_core::types::Application {
        id: Id::new(),
        opportunity_id: fixture.opp.id,
        platform: SourceKind::Greenhouse,
        status,
        form_data: Some(metadata),
        screenshot_path: None,
        submitted_at: None,
        created_at: Utc::now(),
    };
    ApplicationRepo::save(fixture.db.pool(), &application)
        .await
        .unwrap();
    application
}

#[tokio::test]
async fn lost_question_notification_recovers_after_restart_with_original_options_once() {
    let fixture = Fixture::new(true, false, false, OpportunityStage::Researched).await;
    let question = "Are you authorized to work in this location?";
    let app=paused_application(&fixture,ApplicationStatus::Filling,serde_json::json!({"__pending_question":question,"__options":["Yes","No"],"__is_sensitive":true})).await;
    let channel = Arc::new(RecoveringChannel::default());
    channel.failures.store(1, Ordering::SeqCst);
    let first = notification_pipeline(&fixture.db, channel.clone())
        .run_once(&notification_only())
        .await
        .unwrap();
    assert!(first
        .errors
        .iter()
        .any(|error| error.contains("channel outage")));
    assert!(channel.inner.sent_messages().is_empty());
    // A fresh pipeline instance has no in-memory knowledge of the question or failed send.
    let recovered = notification_pipeline(&fixture.db, channel.clone())
        .run_once(&notification_only())
        .await
        .unwrap();
    assert!(recovered.errors.is_empty());
    let messages = channel.inner.sent_messages();
    assert_eq!(messages.len(), 1);
    let prompt = &messages[0];
    assert!(prompt.text.contains(question));
    assert!(prompt.text.contains("Yes | No"));
    let metadata = prompt.metadata.as_ref().unwrap();
    assert_eq!(metadata["pending_question_app_id"], app.id.to_string());
    assert_eq!(metadata["is_sensitive"], true);
    notification_pipeline(&fixture.db, channel.clone())
        .run_once(&notification_only())
        .await
        .unwrap();
    assert_eq!(
        channel.inner.sent_messages().len(),
        1,
        "A delivered question must not be resent every scheduled pass"
    );
    assert_eq!(fixture.driver.clicks.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn lost_captcha_notification_recovers_after_restart_without_auto_submitting() {
    let fixture = Fixture::new(true, false, false, OpportunityStage::Researched).await;
    let app = paused_application(
        &fixture,
        ApplicationStatus::Filling,
        serde_json::json!({"__captcha":true,"__apply_url":fixture.opp.url}),
    )
    .await;
    let channel = Arc::new(RecoveringChannel::default());
    channel.failures.store(1, Ordering::SeqCst);
    notification_pipeline(&fixture.db, channel.clone())
        .run_once(&notification_only())
        .await
        .unwrap();
    assert!(channel.inner.sent_messages().is_empty());
    notification_pipeline(&fixture.db, channel.clone())
        .run_once(&notification_only())
        .await
        .unwrap();
    let messages = channel.inner.sent_messages();
    assert_eq!(messages.len(), 1);
    assert!(matches!(
        messages[0].kind,
        get_hired_core::traits::OutboundKind::CaptchaAlert
    ));
    let metadata = messages[0].metadata.as_ref().unwrap();
    assert_eq!(metadata["captcha"], true);
    assert_eq!(metadata["application_id"], app.id.to_string());
    assert!(messages[0]
        .buttons
        .iter()
        .any(|button| button.callback_data == format!("complete_app:{}", app.id)));
    notification_pipeline(&fixture.db, channel.clone())
        .run_once(&notification_only())
        .await
        .unwrap();
    assert_eq!(channel.inner.sent_messages().len(), 1);
    assert_eq!(
        fixture.applications().await[0].status,
        ApplicationStatus::Filling
    );
    assert_eq!(fixture.driver.clicks.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn failed_application_attention_is_recovered_without_running_apply_again() {
    let fixture = Fixture::new(true, false, false, OpportunityStage::Researched).await;
    let app = paused_application(
        &fixture,
        ApplicationStatus::Failed,
        serde_json::json!({"__fill_errors":["Required phone field missing"]}),
    )
    .await;
    let channel = Arc::new(RecoveringChannel::default());
    notification_pipeline(&fixture.db, channel.clone())
        .run_once(&notification_only())
        .await
        .unwrap();
    let messages = channel.inner.sent_messages();
    assert_eq!(messages.len(), 1);
    assert!(messages[0].text.contains("needs attention"));
    assert!(messages[0].text.contains(&app.id.to_string()));
    notification_pipeline(&fixture.db, channel.clone())
        .run_once(&notification_only())
        .await
        .unwrap();
    assert_eq!(channel.inner.sent_messages().len(), 1);
    assert_eq!(
        fixture.applications().await[0].status,
        ApplicationStatus::Failed
    );
}
