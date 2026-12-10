//! Follow-up message generator for unanswered outreach threads (max 2 follow-ups, ~5 days apart).

use std::sync::Arc;

use chrono::Utc;
use serde::Deserialize;

use get_hired_core::profile::UserProfile;
use get_hired_core::types::{Contact, Draft, DraftStatus, Id, MessageChannel, Opportunity};
use get_hired_llm::provider::{ChatMessage, CompletionRequest, LlmProvider};

use crate::clean_json_response;

const MAX_FOLLOWUP_CHARS: usize = 550;

/// Generates brief, polite follow-up emails referencing an earlier outreach thread.
pub struct FollowupGenerator {
    llm: Arc<dyn LlmProvider>,
}

impl FollowupGenerator {
    pub fn new(llm: Arc<dyn LlmProvider>) -> Self {
        Self { llm }
    }

    /// Generate follow-up #`followup_number` (1 or 2) as a new [`Draft`] pending approval.
    pub async fn generate(
        &self,
        original_draft: &Draft,
        opp: &Opportunity,
        contact: &Contact,
        profile: &UserProfile,
        followup_number: i32,
    ) -> anyhow::Result<Draft> {
        let system_prompt = format!(
            "Write a short, polite follow-up email (#{} of 2) replying in the same thread.\n\
             Keep it strictly under {} characters, friendly, no guilt-tripping, and reference the original note lightly.\n\
             Return ONLY JSON: {{\"body\": \"...\"}}",
            followup_number, MAX_FOLLOWUP_CHARS
        );

        let user_prompt = format!(
            "Candidate: {}\nRecipient: {} ({})\nCompany: {}\nOriginal Subject: {}\nOriginal Message:\n{}",
            profile.name,
            contact.name,
            contact.role.as_deref().unwrap_or("Team"),
            opp.company,
            original_draft.subject.as_deref().unwrap_or("-"),
            original_draft.body
        );

        let req = CompletionRequest::new(vec![
            ChatMessage::system(system_prompt),
            ChatMessage::user(user_prompt),
        ])
        .with_temperature(0.4);

        let body = match self.llm.complete(req).await {
            Ok(resp) => {
                let cleaned = clean_json_response(&resp.content);
                serde_json::from_str::<FollowupPayload>(cleaned)
                    .map(|p| p.body)
                    .unwrap_or_else(|_| {
                        default_followup_body(&contact.name, &profile.name, followup_number)
                    })
            }
            Err(_) => default_followup_body(&contact.name, &profile.name, followup_number),
        };

        let capped: String = body.chars().take(MAX_FOLLOWUP_CHARS).collect();
        let subject = original_draft.subject.as_deref().map(|s| {
            if s.to_lowercase().starts_with("re:") {
                s.to_string()
            } else {
                format!("Re: {}", s)
            }
        });

        let draft = Draft {
            id: Id::new(),
            opportunity_id: opp.id,
            contact_id: contact.id,
            channel: MessageChannel::Email,
            subject,
            body: capped,
            evidence_refs: original_draft.evidence_refs.clone(),
            hook: original_draft.hook.clone(),
            status: DraftStatus::PendingApproval,
            created_at: Utc::now(),
        };
        crate::drafter::MessageDrafter::new(self.llm.clone())
            .verify_existing(&draft, profile)
            .await?;
        Ok(draft)
    }
}

fn default_followup_body(contact_name: &str, sender_name: &str, num: i32) -> String {
    if num <= 1 {
        format!(
            "Hi {},\n\nJust bumping my note below in case it got buried — still very interested in what you're building and would love to connect briefly if you have 10 minutes this week.\n\nBest,\n{}",
            contact_name, sender_name
        )
    } else {
        format!(
            "Hi {},\n\nOne last quick follow-up before I close the loop — happy to share code samples or jump on a brief call whenever timing makes sense.\n\nBest,\n{}",
            contact_name, sender_name
        )
    }
}

#[derive(Debug, Deserialize)]
struct FollowupPayload {
    body: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_core::types::SourceKind;
    use get_hired_llm::faux::FauxProvider;

    #[tokio::test]
    async fn test_followup_generation() {
        let faux = Arc::new(FauxProvider::new());
        faux.queue_response(
            serde_json::json!({
                "body": "Hi Alex, bumping my note from last week — still keen to chat!"
            })
            .to_string(),
        );
        faux.queue_response(
            serde_json::json!({"verified":true,"issues":[],"revised_body":null}).to_string(),
        );
        let gen = FollowupGenerator::new(faux);
        let opp = Opportunity::new("Rust Eng", "HyperionDB", SourceKind::YcDirectory);
        let contact = Contact::new("Alex");
        let profile = UserProfile::new("Ada", "ada@example.com");
        let orig = Draft {
            id: Id::new(),
            opportunity_id: opp.id,
            contact_id: contact.id,
            channel: MessageChannel::Email,
            subject: Some("Rust engine".to_string()),
            body: "Initial note".to_string(),
            evidence_refs: vec![],
            hook: None,
            status: DraftStatus::Sent,
            created_at: Utc::now(),
        };

        let fu = gen
            .generate(&orig, &opp, &contact, &profile, 1)
            .await
            .unwrap();
        assert_eq!(fu.subject.as_deref(), Some("Re: Rust engine"));
        assert!(fu.body.contains("bumping my note"));
    }
}
