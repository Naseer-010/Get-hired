//! Recovery of pending outreach after a resume/evidence refresh.
use std::sync::Arc;

use chrono::Utc;
use get_hired_channels::MockChannel;
use get_hired_core::{
    evidence::{Evidence, EvidenceCategory},
    profile::UserProfile,
    types::{
        Contact, Draft, DraftStatus, Id, MessageChannel, Opportunity, OpportunityStage,
        SafetyLimits, SourceKind,
    },
};
use get_hired_llm::faux::FauxProvider;
use get_hired_outreach::{
    DossierResearcher, FollowupGenerator, MessageDrafter, MockEmailSender, OpportunityScorer,
};
use get_hired_pipeline::Pipeline;
use get_hired_store::{
    repos::{ActionRepo, ContactRepo, DraftRepo, OpportunityRepo, ProfileRepo},
    Database,
};

struct RecoveryFixture {
    db: Database,
    pipeline: Pipeline,
    old: Draft,
    current_evidence: Id,
    llm: Arc<FauxProvider>,
    sender: Arc<MockEmailSender>,
    channel: Arc<MockChannel>,
}
impl RecoveryFixture {
    async fn new() -> Self {
        let db = Database::in_memory().await.unwrap();
        let mut profile = UserProfile::new("Ada Lovelace", "ada@example.com");
        let current = Evidence::new(
            EvidenceCategory::Project,
            "Built a Rust task scheduler",
            "resume:current",
        );
        let current_evidence = current.id;
        profile.evidence_bank.add(current);
        ProfileRepo::save_with_evidence(db.pool(), &profile)
            .await
            .unwrap();
        let mut opp = Opportunity::new("Rust Engineer", "Example Systems", SourceKind::Greenhouse);
        opp.stage = OpportunityStage::PendingApproval;
        opp.score = Some(0.95);
        opp.description = Some("Building scheduling tools with Rust".into());
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
        let mut contact = Contact::new("Hiring Manager");
        contact.email = Some("hiring@example.com".into());
        ContactRepo::upsert(db.pool(), &contact).await.unwrap();
        ContactRepo::link_to_opportunity(db.pool(), &opp.id.to_string(), &contact.id.to_string())
            .await
            .unwrap();
        let old = Draft {
            id: Id::new(),
            opportunity_id: opp.id,
            contact_id: contact.id,
            channel: MessageChannel::Email,
            subject: Some("Previous experience".into()),
            body: "I built the superseded project.".into(),
            evidence_refs: vec![Id::new()],
            hook: None,
            status: DraftStatus::PendingApproval,
            created_at: Utc::now(),
        };
        DraftRepo::insert(db.pool(), &old).await.unwrap();
        let llm = Arc::new(FauxProvider::new());
        llm.queue_responses(vec![serde_json::json!({"subject":"Rust scheduling tools","body":"Hi, I built a Rust task scheduler and would welcome a short chat about the role.","hook_used":"Building scheduling tools with Rust","evidence_ids":[current_evidence.to_string()]}).to_string(),serde_json::json!({"verified":true,"issues":[],"revised_body":null}).to_string()]);
        let sender = Arc::new(MockEmailSender::new());
        let channel = Arc::new(MockChannel::new());
        let pipeline = Pipeline::new(
            db.clone(),
            vec![],
            OpportunityScorer::new(llm.clone()),
            DossierResearcher::offline(llm.clone()).unwrap(),
            Pipeline::default_hooks(Some(profile)),
            Some(channel.clone()),
            false,
        )
        .with_outreach(
            MessageDrafter::new(llm.clone()),
            FollowupGenerator::new(llm.clone()),
            sender.clone(),
            Some("ada@example.com".into()),
            SafetyLimits {
                dry_run: false,
                ..Default::default()
            },
            vec![],
        );
        Self {
            db,
            pipeline,
            old,
            current_evidence,
            llm,
            sender,
            channel,
        }
    }
}

#[tokio::test]
async fn refreshed_profile_regenerates_verified_draft_under_a_new_approval_identity() {
    let fixture = RecoveryFixture::new().await;
    let replacement_id = fixture
        .pipeline
        .regenerate_draft(&fixture.old.id.to_string())
        .await
        .unwrap();
    assert_ne!(replacement_id, fixture.old.id.to_string());
    let old = DraftRepo::get_by_id(fixture.db.pool(), &fixture.old.id.to_string())
        .await
        .unwrap();
    assert_eq!(old.status, DraftStatus::Skipped);
    let replacement = DraftRepo::get_by_id(fixture.db.pool(), &replacement_id)
        .await
        .unwrap();
    assert_eq!(replacement.status, DraftStatus::PendingApproval);
    assert_eq!(replacement.evidence_refs, vec![fixture.current_evidence]);
    assert_eq!(replacement.opportunity_id, fixture.old.opportunity_id);
    assert_eq!(replacement.contact_id, fixture.old.contact_id);
    assert!(!replacement
        .evidence_refs
        .contains(&fixture.old.evidence_refs[0]));
    assert!(replacement.body.contains("Rust task scheduler"));
    assert_eq!(
        fixture.llm.get_requests().len(),
        2,
        "Replacement must pass generation and separate evidence verification"
    );
    assert!(
        fixture.sender.sent_emails().is_empty(),
        "Regeneration only prepares a new human review"
    );
    assert!(ActionRepo::get(fixture.db.pool(), &replacement_id)
        .await
        .unwrap()
        .is_none());
    let cards = fixture.channel.sent_messages();
    assert_eq!(cards.len(), 1);
    assert!(cards[0].buttons.iter().any(|button| button.callback_data
        == format!(
            "approve:{}:{}",
            replacement.id,
            replacement.review_card_token(false)
        )));
}

#[tokio::test]
async fn uncertain_delivery_intent_blocks_regeneration_and_preserves_original_review() {
    let fixture = RecoveryFixture::new().await;
    let id = fixture.old.id.to_string();
    assert!(ActionRepo::claim(
        fixture.db.pool(),
        &id,
        Some("hiring@example.com"),
        "original reviewed message"
    )
    .await
    .unwrap());
    let error = fixture.pipeline.regenerate_draft(&id).await.unwrap_err();
    assert!(error.to_string().contains("intent"));
    let old = DraftRepo::get_by_id(fixture.db.pool(), &id).await.unwrap();
    assert_eq!(old.status, DraftStatus::PendingApproval);
    assert_eq!(old.body, fixture.old.body);
    assert_eq!(
        DraftRepo::by_status(fixture.db.pool(), DraftStatus::PendingApproval, 10)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(fixture.llm.get_requests().is_empty());
    assert!(fixture.sender.sent_emails().is_empty());
    assert!(fixture.channel.sent_messages().is_empty());
    assert!(ActionRepo::get(fixture.db.pool(), &id)
        .await
        .unwrap()
        .unwrap()
        .receipt
        .is_none());
}
