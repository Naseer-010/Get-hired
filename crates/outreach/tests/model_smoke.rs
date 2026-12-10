//! Opt-in real inference with strictly in-memory action adapters.
//! GET_HIRED_SMOKE_PROVIDER, GET_HIRED_SMOKE_MODEL, optional BASE_URL/API_KEY.
use get_hired_core::{
    approval::{ApprovalDecision, ApprovalGate},
    evidence::{Evidence, EvidenceCategory},
    profile::UserProfile,
    types::{Contact, MessageChannel, Opportunity, SourceKind},
};
use get_hired_llm::{build_provider, LlmConfig};
use get_hired_outreach::{
    EmailPayload, EmailSender, MessageDrafter, MockEmailSender, OpportunityScorer,
};
use std::sync::Arc;

#[tokio::test]
#[ignore = "Uses a configured real model; run explicitly with GET_HIRED_SMOKE_* variables"]
async fn real_model_with_mock_actions() -> anyhow::Result<()> {
    let config = LlmConfig {
        provider: std::env::var("GET_HIRED_SMOKE_PROVIDER")?,
        model: std::env::var("GET_HIRED_SMOKE_MODEL")?,
        api_key: std::env::var("GET_HIRED_SMOKE_API_KEY").ok(),
        base_url: std::env::var("GET_HIRED_SMOKE_BASE_URL").ok(),
        max_tokens: 2048,
        ..Default::default()
    };
    let model = build_provider(&config)?;
    let mut profile = UserProfile::new("Test Candidate", "candidate@example.com");
    profile.skills = vec!["Rust".into()];
    profile.evidence_bank.add(Evidence::new(
        EvidenceCategory::Project,
        "Built a small Rust HTTP service",
        "smoke fixture",
    ));
    let mut opportunity = Opportunity::new("Rust Engineer", "Example Company", SourceKind::Manual);
    opportunity.description = Some("Develop Rust HTTP services".into());
    let score = OpportunityScorer::new(model.clone())
        .score(&opportunity, &profile)
        .await?;
    assert!((0.0..=1.0).contains(&score.score));
    let drafter = MessageDrafter::new(model);
    let contact = Contact::new("Hiring Team");
    let result = drafter
        .draft_and_verify(
            &opportunity,
            None,
            &contact,
            &profile,
            MessageChannel::Email,
        )
        .await?;
    drafter.verify_existing(&result.draft, &profile).await?;
    let sender = Arc::new(MockEmailSender::new());
    let approved = ApprovalGate::new(true).mint(
        EmailPayload {
            to: "hiring@example.com".into(),
            from: profile.email,
            subject: result.draft.subject.unwrap_or_default(),
            body: result.draft.body,
            thread_id: None,
        },
        ApprovalDecision::Human {
            approver: "explicit smoke test".into(),
            channel: "test".into(),
        },
    )?;
    assert!(sender.send_email(approved).await?.dry_run);
    assert_eq!(sender.sent_emails().len(), 1);
    Ok(())
}
