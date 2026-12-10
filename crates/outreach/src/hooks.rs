//! Pipeline hooks, including the "Improve my selection chances" coach hook.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use get_hired_core::events::{EventKind, PipelineEvent};
use get_hired_core::profile::UserProfile;
use get_hired_core::traits::{Hook, HookAction};

/// Suggestions attached to a scored opportunity to improve selection chances.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectionCoachAnnotations {
    pub suggestions: Vec<String>,
}

/// Evaluates `OpportunityScored` events and attaches actionable suggestions
/// grounded in the user's [`UserProfile`] and [`EvidenceBank`].
///
/// Expected `event.data` JSON shape (when emitted by pipeline):
/// `{ "title": "...", "company": "...", "source": "...", "score": 0.85, "missing_skills": [...], "matched_skills": [...], "has_contact": bool }`
pub struct SelectionCoachHook {
    profile: UserProfile,
}

impl SelectionCoachHook {
    pub fn new(profile: UserProfile) -> Self {
        Self { profile }
    }
}

impl Hook for SelectionCoachHook {
    fn on(&self, event: &PipelineEvent) -> HookAction {
        if !matches!(
            event.kind,
            EventKind::OpportunityScored
                | EventKind::DraftGenerated
                | EventKind::ApplicationDrafted
                | EventKind::ApplicationStarted
        ) {
            return HookAction::Continue;
        }

        let Some(ref data) = event.data else {
            return HookAction::Continue;
        };

        let mut suggestions = Vec::new();

        let title = data.get("title").and_then(Value::as_str).unwrap_or("");
        let company = data.get("company").and_then(Value::as_str).unwrap_or("");
        let source = data.get("source").and_then(Value::as_str).unwrap_or("");

        // 1. Highlight the strongest matching project or achievement from EvidenceBank
        let hits = self
            .profile
            .evidence_bank
            .search(&format!("{} {}", title, company));
        if let Some(best) = hits.first() {
            suggestions.push(format!("Lead with verified evidence: \"{}\"", best.claim));
        } else if let Some(proj) = self.profile.projects.first() {
            suggestions.push(format!(
                "Include a concrete metric from project '{}' in your opener",
                proj.name
            ));
        }

        // 2. Address skill gaps flagged by the scorer
        if let Some(missing) = data.get("missing_skills").and_then(Value::as_array) {
            let gaps: Vec<&str> = missing.iter().filter_map(Value::as_str).take(2).collect();
            if !gaps.is_empty() {
                suggestions.push(format!(
                    "Bridge skill gap ({}) by linking a related system you built",
                    gaps.join(", ")
                ));
            }
        }

        // 3. Channel-specific tip based on source
        if source.contains("yc") || source.contains("hacker_news") {
            suggestions.push(
                "Early-stage founders respond best to a 3-sentence note + live GitHub/demo link"
                    .to_string(),
            );
        } else if source.contains("greenhouse")
            || source.contains("lever")
            || source.contains("ashby")
        {
            suggestions.push(
                "Apply via ATS AND reach out directly to an engineering lead with a specific product observation"
                    .to_string(),
            );
        }

        if suggestions.is_empty() {
            return HookAction::Continue;
        }

        HookAction::Annotate(serde_json::json!({
            "suggestions": suggestions,
        }))
    }
}

/// Manages registered pipeline [`Hook`] plugins and merges their annotations.
#[derive(Default)]
pub struct HookRegistry {
    hooks: Vec<Box<dyn Hook>>,
}

impl HookRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, hook: Box<dyn Hook>) {
        self.hooks.push(hook);
    }

    /// Run all hooks for an event, returning collected annotations or veto reason.
    pub fn dispatch(&self, event: &PipelineEvent) -> Result<Vec<Value>, String> {
        let mut annotations = Vec::new();
        for h in &self.hooks {
            match h.on(event) {
                HookAction::Continue => {}
                HookAction::Annotate(v) | HookAction::Modify(v) => annotations.push(v),
                HookAction::Veto(reason) => return Err(reason),
            }
        }
        Ok(annotations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_core::profile::Project;
    use get_hired_core::types::Id;

    #[test]
    fn test_selection_coach_hook_annotates_scored_event() {
        let mut profile = UserProfile::new("Ada", "ada@example.com");
        profile.skills = vec!["Rust".to_string()];
        profile.projects.push(Project {
            name: "oxide-cache".to_string(),
            description: Some("Rust distributed cache".to_string()),
            url: None,
            repo: None,
            tech_stack: vec!["Rust".to_string()],
            highlights: vec![],
        });
        profile.build_evidence_bank();

        let mut registry = HookRegistry::new();
        registry.register(Box::new(SelectionCoachHook::new(profile)));

        let ev = PipelineEvent::new(EventKind::OpportunityScored)
            .with_opportunity(Id::new())
            .with_data(serde_json::json!({
                "title": "Rust Systems Engineer",
                "company": "HyperionDB",
                "source": "yc_directory",
                "score": 0.90,
                "missing_skills": ["Kubernetes"]
            }));

        let notes = registry.dispatch(&ev).unwrap();
        assert_eq!(notes.len(), 1);
        let suggestions = notes[0]["suggestions"].as_array().unwrap();
        assert!(suggestions.len() >= 2);
    }
}
