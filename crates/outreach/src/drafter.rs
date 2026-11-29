//! Personalized outreach drafting with strict EvidenceBank verification and length caps.

use std::sync::Arc;

use chrono::Utc;
use serde::Deserialize;
use tracing::{debug, instrument, warn};

use get_hired_core::evidence::Evidence;
use get_hired_core::profile::UserProfile;
use get_hired_core::types::{
    Contact, Dossier, Draft, DraftStatus, Id, MessageChannel, Opportunity,
};
use get_hired_llm::provider::{ChatMessage, CompletionRequest, LlmProvider};

use crate::clean_json_response;

const MAX_EMAIL_BODY_CHARS: usize = 950;
const MAX_DM_BODY_CHARS: usize = 480;

/// Output of drafting + evidence verification.
#[derive(Debug, Clone)]
pub struct DraftResult {
    pub draft: Draft,
    pub verification_notes: Vec<String>,
}

/// Drafts concise, hook-led outreach messages using the strong `drafting_llm`
/// and runs a verifier pass against the user's [`EvidenceBank`].
pub struct MessageDrafter {
    llm: Arc<dyn LlmProvider>,
}

impl MessageDrafter {
    pub fn new(llm: Arc<dyn LlmProvider>) -> Self {
        Self { llm }
    }

    /// Generate and verify a draft message for `opportunity` -> `contact` over `channel`.
    #[instrument(skip(self, opp, dossier, contact, profile), fields(company = %opp.company, channel = %channel))]
    pub async fn draft_and_verify(
        &self,
        opp: &Opportunity,
        dossier: Option<&Dossier>,
        contact: &Contact,
        profile: &UserProfile,
        channel: MessageChannel,
    ) -> anyhow::Result<DraftResult> {
        let max_chars = match channel {
            MessageChannel::Email => MAX_EMAIL_BODY_CHARS,
            _ => MAX_DM_BODY_CHARS,
        };

        let query = format!(
            "{} {} {}",
            opp.title,
            opp.description.as_deref().unwrap_or(""),
            dossier
                .and_then(|d| d.tech_stack.first().map(String::as_str))
                .unwrap_or("")
        );
        let mut relevant: Vec<&Evidence> = profile.evidence_bank.search(&query);
        if relevant.is_empty() {
            relevant = profile.evidence_bank.entries.iter().take(5).collect();
        } else {
            relevant.truncate(6);
        }

        let evidence_list = if relevant.is_empty() {
            "(no evidence entries available — do NOT invent specific projects or metrics)".to_string()
        } else {
            relevant
                .iter()
                .map(|e| match &e.details {
                    Some(d) => format!("[{}] {} — {}", e.id, e.claim, d),
                    None => format!("[{}] {}", e.id, e.claim),
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        let hook_text = dossier
            .and_then(|d| d.hook.as_deref())
            .or_else(|| opp.description.as_deref().map(|s| &s[..s.len().min(180)]))
            .unwrap_or("your team's recent work");

        let system_prompt = format!(
            "You write high-signal, human-sounding cold outreach for a job candidate.\n\
             RULES:\n\
             1. Open with the specific hook about their company.\n\
             2. Mention ONE relevant project/experience from the Verified Evidence list — NEVER invent skills, metrics, companies, or achievements not in the Verified Evidence.\n\
             3. End with a small, low-friction ask (e.g., 15-min chat or quick question).\n\
             4. Keep body strictly under {} characters (short, plain text, no hype/buzzwords).\n\
             5. Return ONLY valid JSON:\n\
             {{\n\
               \"subject\": \"short subject line (null for DM channels)\",\n\
               \"body\": \"message body\",\n\
               \"hook_used\": \"hook summary\",\n\
               \"evidence_ids\": [\"uuid-from-verified-evidence\"]\n\
             }}",
            max_chars
        );

        let user_prompt = format!(
            "Candidate: {} ({})\n\
             Channel: {}\n\
             Recipient: {} ({})\n\
             Company: {}\n\
             Role: {}\n\
             Company Summary: {}\n\
             Research Hook: {}\n\n\
             Verified Evidence Bank (cite UUIDs you rely on):\n{}\n",
            profile.name,
            profile.headline.as_deref().unwrap_or("Engineer"),
            channel,
            contact.name,
            contact.role.as_deref().unwrap_or("Founder / Team"),
            opp.company,
            opp.title,
            dossier
                .and_then(|d| d.company_summary.as_deref())
                .unwrap_or("-"),
            hook_text,
            evidence_list
        );

        let req = CompletionRequest::new(vec![
            ChatMessage::system(system_prompt),
            ChatMessage::user(user_prompt),
        ])
        .with_temperature(0.5);

        let resp = self.llm.complete(req).await?;
        let cleaned = clean_json_response(&resp.content);
        let generated: LlmDraftPayload = serde_json::from_str(cleaned).map_err(|e| {
            anyhow::anyhow!("Failed to parse generated draft JSON ({}): {}", e, resp.content)
        })?;

        let mut evidence_refs: Vec<Id> = generated
            .evidence_ids
            .iter()
            .filter_map(|s| uuid::Uuid::parse_str(s.trim()).ok().map(Id))
            .collect();

        // Fallback: if LLM forgot UUIDs or returned invalid ones, keep only valid ones from bank
        evidence_refs.retain(|id| profile.evidence_bank.entries.iter().any(|e| e.id == *id));
        if evidence_refs.is_empty() && !relevant.is_empty() {
            evidence_refs.push(relevant[0].id);
        }

        // Validate evidence references
        profile
            .evidence_bank
            .validate_refs(&evidence_refs)
            .map_err(|e| anyhow::anyhow!("Evidence validation failed: {}", e))?;

        let (verified_body, verification_notes) = self
            .verify_draft(&generated.body, &evidence_list, max_chars)
            .await?;

        let subject = match channel {
            MessageChannel::Email => Some(
                generated
                    .subject
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("{} — {}", opp.title, opp.company)),
            ),
            _ => None,
        };

        let draft = Draft {
            id: Id::new(),
            opportunity_id: opp.id,
            contact_id: contact.id,
            channel,
            subject,
            body: verified_body,
            evidence_refs,
            hook: generated.hook_used.or_else(|| Some(hook_text.to_string())),
            status: DraftStatus::PendingApproval,
            created_at: Utc::now(),
        };

        Ok(DraftResult {
            draft,
            verification_notes,
        })
    }

    async fn verify_draft(
        &self,
        body: &str,
        evidence_list: &str,
        max_chars: usize,
    ) -> anyhow::Result<(String, Vec<String>)> {
        let mut candidate_body = enforce_length_cap(body.trim(), max_chars);
        let mut notes = Vec::new();
        if body.trim().chars().count() > max_chars {
            notes.push(format!("Trimmed draft to {} char cap", max_chars));
        }

        let verifier_sys = "You are a strict fact-checking verifier.\n\
            Check whether every claim about the candidate in <draft> is supported by <evidence_bank>.\n\
            Return ONLY JSON:\n\
            {\"verified\": true/false, \"issues\": [\"...\"], \"revised_body\": null or \"corrected draft within length limit\"}";

        let verifier_user = format!(
            "<evidence_bank>\n{}\n</evidence_bank>\n\n<draft>\n{}\n</draft>",
            evidence_list, candidate_body
        );

        let req = CompletionRequest::new(vec![
            ChatMessage::system(verifier_sys),
            ChatMessage::user(verifier_user),
        ])
        .with_temperature(0.0);

        match self.llm.complete(req).await {
            Ok(resp) => {
                let cleaned = clean_json_response(&resp.content);
                if let Ok(v) = serde_json::from_str::<LlmVerifyPayload>(cleaned) {
                    debug!(verified = v.verified, issues = ?v.issues, "Verifier pass complete");
                    notes.extend(v.issues);
                    if !v.verified {
                        if let Some(revised) = v.revised_body.filter(|s| !s.trim().is_empty()) {
                            candidate_body = enforce_length_cap(revised.trim(), max_chars);
                            notes.push("Applied verifier-revised grounded draft".to_string());
                        } else {
                            anyhow::bail!(
                                "Draft failed evidence verification without safe revision: {:?}",
                                notes
                            );
                        }
                    }
                }
            }
            Err(e) => {
                warn!("Verifier call failed ({}); retaining length-capped draft", e);
                notes.push(format!("Verifier skipped due to LLM error: {}", e));
            }
        }

        Ok((candidate_body, notes))
    }
}

fn enforce_length_cap(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let truncated: String = text.chars().take(max_chars.saturating_sub(3)).collect();
    if let Some(last_space) = truncated.rfind(' ') {
        format!("{}...", &truncated[..last_space])
    } else {
        format!("{}...", truncated)
    }
}

#[derive(Debug, Deserialize)]
struct LlmDraftPayload {
    #[serde(default)]
    subject: Option<String>,
    body: String,
    #[serde(default)]
    hook_used: Option<String>,
    #[serde(default)]
    evidence_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct LlmVerifyPayload {
    verified: bool,
    #[serde(default)]
    issues: Vec<String>,
    #[serde(default)]
    revised_body: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_core::evidence::{Evidence, EvidenceCategory};
    use get_hired_core::types::SourceKind;
    use get_hired_llm::faux::FauxProvider;

    #[tokio::test]
    async fn test_draft_and_verify_with_evidence_grounding() {
        let faux = Arc::new(FauxProvider::new());
        let mut profile = UserProfile::new("Ada", "ada@example.com");
        let ev = Evidence::new(
            EvidenceCategory::Project,
            "Built distributed-cache in Rust",
            "github",
        );
        let ev_id = ev.id;
        profile.evidence_bank.add(ev);

        // Queue draft response + verifier pass response
        faux.queue_responses(vec![
            serde_json::json!({
                "subject": "Your W25 Rust storage engine",
                "body": "Hi Alex, loved your W25 storage benchmark. I built distributed-cache in Rust and would love a quick 15-min chat.",
                "hook_used": "W25 storage benchmark",
                "evidence_ids": [ev_id.to_string()]
            })
            .to_string(),
            serde_json::json!({
                "verified": true,
                "issues": [],
                "revised_body": null
            })
            .to_string(),
        ]);

        let drafter = MessageDrafter::new(faux);
        let opp = Opportunity::new("Founding Eng", "HyperionDB", SourceKind::YcDirectory);
        let contact = Contact::new("Alex");

        let res = drafter
            .draft_and_verify(&opp, None, &contact, &profile, MessageChannel::Email)
            .await
            .unwrap();

        assert_eq!(res.draft.status, DraftStatus::PendingApproval);
        assert_eq!(res.draft.evidence_refs, vec![ev_id]);
        assert!(res.draft.body.contains("distributed-cache"));
    }

    #[tokio::test]
    async fn test_verifier_revises_unverified_claim_and_caps_dm_length() {
        let faux = Arc::new(FauxProvider::new());
        let mut profile = UserProfile::new("Ada", "ada@example.com");
        profile.evidence_bank.add(Evidence::new(
            EvidenceCategory::Skill,
            "Proficient in Rust",
            "profile",
        ));

        let long_claim = "Hi! ".to_string() + &"word ".repeat(150);
        faux.queue_responses(vec![
            serde_json::json!({
                "subject": null,
                "body": long_claim,
                "hook_used": "YC launch",
                "evidence_ids": []
            })
            .to_string(),
            serde_json::json!({
                "verified": false,
                "issues": ["Trimmed and verified claim"],
                "revised_body": "Hi Sam, congrats on the YC launch! I write production Rust and would love to connect."
            })
            .to_string(),
        ]);

        let drafter = MessageDrafter::new(faux);
        let opp = Opportunity::new("Systems Eng", "Acme", SourceKind::YcDirectory);
        let contact = Contact::new("Sam");

        let res = drafter
            .draft_and_verify(&opp, None, &contact, &profile, MessageChannel::LinkedIn)
            .await
            .unwrap();

        assert!(res.draft.subject.is_none());
        assert!(res.draft.body.len() <= MAX_DM_BODY_CHARS);
        assert!(res.draft.body.contains("production Rust"));
    }
}
