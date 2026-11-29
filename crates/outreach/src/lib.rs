//! Drafting, evidence verification, Gmail OAuth2 sending, follow-ups,
//! scoring, company dossier research, and selection-coach hooks.
//!
//! Security boundaries:
//! - `scorer` and `dossier` hold NO email-sending tools.
//! - `EmailSender::send_email` ONLY accepts an `Approved<EmailPayload>` token
//!   minted by [`get_hired_core::ApprovalGate`].

pub mod dossier;
pub mod drafter;
pub mod followup;
pub mod gmail;
pub mod hooks;
pub mod scorer;

pub use dossier::{DossierResearcher, DossierResult};
pub use drafter::{DraftResult, MessageDrafter};
pub use followup::FollowupGenerator;
pub use gmail::{
    EmailPayload, EmailSender, GmailClient, GmailOAuthConfig, MockEmailSender, SendReceipt,
    ThreadReplyStatus,
};
pub use hooks::{HookRegistry, SelectionCoachHook};
pub use scorer::{OpportunityScorer, ScoreOutput};

/// Strip optional markdown code fences around LLM JSON output.
pub(crate) fn clean_json_response(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(after) = trimmed.strip_prefix("```json") {
        if let Some(inner) = after.strip_suffix("```") {
            return inner.trim();
        }
    }
    if let Some(after) = trimmed.strip_prefix("```") {
        if let Some(inner) = after.strip_suffix("```") {
            return inner.trim();
        }
    }
    trimmed
}
