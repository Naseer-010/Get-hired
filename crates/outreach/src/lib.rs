//! Scoring, company dossier research, and selection-coach hooks for `get-hired`.
//!
//! Notice the security boundary: research and scoring modules here hold ONLY
//! read-only HTTP and LLM completion access — zero sending or submission capabilities.

pub mod dossier;
pub mod hooks;
pub mod scorer;

pub use dossier::{DossierResearcher, DossierResult};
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
