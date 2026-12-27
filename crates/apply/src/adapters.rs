//! ATS platform adapters: Greenhouse, Lever, Ashby, and Workable.

use serde_json::Value;

use get_hired_core::profile::UserProfile;
use get_hired_core::types::{Dossier, Opportunity, SourceKind};
use get_hired_llm::provider::LlmProvider;
use get_hired_store::models::AnswerBankRow;

use crate::browser::{FillAction, PageSnapshot};
use crate::questions::{resolve_form_fields, MissingQuestion};

/// Planned browser form actions and metadata for one application attempt.
#[derive(Debug, Clone)]
pub struct FillPlan {
    pub platform: SourceKind,
    pub actions: Vec<FillAction>,
    pub form_data: Value,
    pub submit_selector: String,
    pub missing_questions: Vec<MissingQuestion>,
}

/// Platform-specific ATS form adapter.
#[async_trait::async_trait]
pub trait AtsAdapter: Send + Sync {
    fn platform(&self) -> SourceKind;
    fn matches_url(&self, url: &str) -> bool;

    async fn prepare_fill_plan(
        &self,
        snapshot: &PageSnapshot,
        profile: &UserProfile,
        saved_answers: &[AnswerBankRow],
        dossier: Option<&Dossier>,
        opp: &Opportunity,
        llm: &dyn LlmProvider,
    ) -> anyhow::Result<FillPlan>;
}

struct AdapterTarget {
    platform: SourceKind,
    default_submit: &'static str,
}

/// Shared implementation helper used by Greenhouse, Lever, Ashby, and Workable adapters.
async fn build_standard_plan(
    target: AdapterTarget,
    snapshot: &PageSnapshot,
    profile: &UserProfile,
    saved_answers: &[AnswerBankRow],
    dossier: Option<&Dossier>,
    opp: &Opportunity,
    llm: &dyn LlmProvider,
) -> anyhow::Result<FillPlan> {
    let resolution =
        resolve_form_fields(&snapshot.fields, profile, saved_answers, dossier, opp, llm).await?;

    let submit_selector = snapshot
        .submit_selector
        .clone()
        .unwrap_or_else(|| target.default_submit.to_string());

    Ok(FillPlan {
        platform: target.platform,
        actions: resolution.actions,
        form_data: resolution.filled_summary,
        submit_selector,
        missing_questions: resolution.missing_questions,
    })
}

/// Greenhouse job-board application adapter (`boards.greenhouse.io`, `job-boards.greenhouse.io`).
pub struct GreenhouseAdapter;

#[async_trait::async_trait]
impl AtsAdapter for GreenhouseAdapter {
    fn platform(&self) -> SourceKind {
        SourceKind::Greenhouse
    }

    fn matches_url(&self, url: &str) -> bool {
        host_matches(url, "greenhouse.io")
    }

    async fn prepare_fill_plan(
        &self,
        snapshot: &PageSnapshot,
        profile: &UserProfile,
        saved_answers: &[AnswerBankRow],
        dossier: Option<&Dossier>,
        opp: &Opportunity,
        llm: &dyn LlmProvider,
    ) -> anyhow::Result<FillPlan> {
        build_standard_plan(
            AdapterTarget {
                platform: SourceKind::Greenhouse,
                default_submit: "#submit_app",
            },
            snapshot,
            profile,
            saved_answers,
            dossier,
            opp,
            llm,
        )
        .await
    }
}

/// Lever job-board application adapter (`jobs.lever.co`).
pub struct LeverAdapter;

#[async_trait::async_trait]
impl AtsAdapter for LeverAdapter {
    fn platform(&self) -> SourceKind {
        SourceKind::Lever
    }

    fn matches_url(&self, url: &str) -> bool {
        host_matches(url, "lever.co")
    }

    async fn prepare_fill_plan(
        &self,
        snapshot: &PageSnapshot,
        profile: &UserProfile,
        saved_answers: &[AnswerBankRow],
        dossier: Option<&Dossier>,
        opp: &Opportunity,
        llm: &dyn LlmProvider,
    ) -> anyhow::Result<FillPlan> {
        // Lever application forms live at `<posting_url>/apply` when opened directly;
        // snapshot captures all fields present on the form.
        build_standard_plan(
            AdapterTarget {
                platform: SourceKind::Lever,
                default_submit: ".postings-btn-submit",
            },
            snapshot,
            profile,
            saved_answers,
            dossier,
            opp,
            llm,
        )
        .await
    }
}

/// Ashby job-board application adapter (`jobs.ashbyhq.com`).
pub struct AshbyAdapter;

#[async_trait::async_trait]
impl AtsAdapter for AshbyAdapter {
    fn platform(&self) -> SourceKind {
        SourceKind::Ashby
    }

    fn matches_url(&self, url: &str) -> bool {
        host_matches(url, "ashbyhq.com")
    }

    async fn prepare_fill_plan(
        &self,
        snapshot: &PageSnapshot,
        profile: &UserProfile,
        saved_answers: &[AnswerBankRow],
        dossier: Option<&Dossier>,
        opp: &Opportunity,
        llm: &dyn LlmProvider,
    ) -> anyhow::Result<FillPlan> {
        build_standard_plan(
            AdapterTarget {
                platform: SourceKind::Ashby,
                default_submit: "button[type=\"submit\"]",
            },
            snapshot,
            profile,
            saved_answers,
            dossier,
            opp,
            llm,
        )
        .await
    }
}

/// Workable job-board application adapter (`apply.workable.com`, `*.workable.com`).
pub struct WorkableAdapter;

#[async_trait::async_trait]
impl AtsAdapter for WorkableAdapter {
    fn platform(&self) -> SourceKind {
        SourceKind::Workable
    }

    fn matches_url(&self, url: &str) -> bool {
        host_matches(url, "workable.com")
    }

    async fn prepare_fill_plan(
        &self,
        snapshot: &PageSnapshot,
        profile: &UserProfile,
        saved_answers: &[AnswerBankRow],
        dossier: Option<&Dossier>,
        opp: &Opportunity,
        llm: &dyn LlmProvider,
    ) -> anyhow::Result<FillPlan> {
        build_standard_plan(
            AdapterTarget {
                platform: SourceKind::Workable,
                default_submit: "button[data-ui=\"application-form-submit\"]",
            },
            snapshot,
            profile,
            saved_answers,
            dossier,
            opp,
            llm,
        )
        .await
    }
}

fn host_matches(value: &str, domain: &str) -> bool {
    url::Url::parse(value).ok().is_some_and(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h == domain || h.ends_with(&format!(".{domain}")))
    })
}

/// Select the right ATS adapter from [`SourceKind`] or listing URL.
pub fn select_adapter(source: &SourceKind, url: &str) -> Option<Box<dyn AtsAdapter>> {
    let adapters: Vec<Box<dyn AtsAdapter>> = vec![
        Box::new(GreenhouseAdapter),
        Box::new(LeverAdapter),
        Box::new(AshbyAdapter),
        Box::new(WorkableAdapter),
    ];

    // Source labels are untrusted; a supported ATS host must be present in the URL.
    let _ = source;

    adapters.into_iter().find(|a| a.matches_url(url))
}

/// Normalize a listing URL to its interactive application form URL where platforms separate them.
pub fn apply_form_url(platform: &SourceKind, url: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(url) else {
        return url.to_string();
    };
    let suffix = match platform {
        SourceKind::Lever | SourceKind::Workable => "/apply",
        SourceKind::Ashby => "/application",
        _ => return url.to_string(),
    };
    let current = parsed.path().trim_end_matches('/');
    if !current.ends_with(suffix) {
        let new_path = format!("{current}{suffix}");
        parsed.set_path(&new_path);
    }
    parsed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::MockBrowserDriver;
    use get_hired_llm::faux::FauxProvider;

    #[test]
    fn rejects_spoofed_ats_hosts_and_preserves_url_query() {
        assert!(select_adapter(
            &SourceKind::Greenhouse,
            "https://greenhouse.io.attacker.test/job"
        )
        .is_none());
        assert!(select_adapter(&SourceKind::Lever, "https://example.com/lever.co/job").is_none());
        assert!(
            select_adapter(&SourceKind::Ashby, "http://jobs.ashbyhq.com/company/job").is_none()
        );
        assert!(select_adapter(
            &SourceKind::Workable,
            "https://workable.com.attacker.test/acme/j/SC01"
        )
        .is_none());
        assert!(select_adapter(
            &SourceKind::Workable,
            "https://example.com/workable.com/j/SC01"
        )
        .is_none());
        assert!(select_adapter(
            &SourceKind::Workable,
            "http://apply.workable.com/acme/j/SC01"
        )
        .is_none());
        assert_eq!(
            apply_form_url(
                &SourceKind::Lever,
                "https://jobs.lever.co/company/123?source=feed"
            ),
            "https://jobs.lever.co/company/123/apply?source=feed"
        );
        assert_eq!(
            apply_form_url(
                &SourceKind::Workable,
                "https://apply.workable.com/acme/j/SC01/?source=widget"
            ),
            "https://apply.workable.com/acme/j/SC01/apply?source=widget"
        );
        assert_eq!(
            apply_form_url(
                &SourceKind::Workable,
                "https://apply.workable.com/acme/j/SC01/apply"
            ),
            "https://apply.workable.com/acme/j/SC01/apply"
        );
    }

    #[tokio::test]
    async fn test_greenhouse_lever_ashby_adapters() {
        let llm = FauxProvider::new();
        llm.queue_response(
            serde_json::json!({
                "unknown": false,
                "answer": "Excited about systems work."
            })
            .to_string(),
        );
        let mut profile = UserProfile::new("Ada Lovelace", "ada@example.com");
        profile.linkedin = Some("https://linkedin.com/in/ada".to_string());
        profile.github = Some("https://github.com/ada".to_string());

        let gh_opp = Opportunity::new("Eng", "Stripe", SourceKind::Greenhouse);
        let gh_snap = MockBrowserDriver::default_snapshot_for_url(
            "https://boards.greenhouse.io/stripe/jobs/1",
        );
        let gh_adapter = select_adapter(&SourceKind::Greenhouse, &gh_snap.url).unwrap();
        let gh_plan = gh_adapter
            .prepare_fill_plan(&gh_snap, &profile, &[], None, &gh_opp, &llm)
            .await
            .unwrap();
        assert_eq!(gh_plan.actions.len(), 4);
        assert_eq!(gh_plan.submit_selector, "#submit_app");

        let lever_opp = Opportunity::new("Eng", "LeverCo", SourceKind::Lever);
        let lever_snap =
            MockBrowserDriver::default_snapshot_for_url("https://jobs.lever.co/leverco/1");
        let lever_plan = LeverAdapter
            .prepare_fill_plan(&lever_snap, &profile, &[], None, &lever_opp, &llm)
            .await
            .unwrap();
        assert_eq!(lever_plan.actions.len(), 3);
        assert_eq!(
            apply_form_url(&SourceKind::Lever, "https://jobs.lever.co/co/123"),
            "https://jobs.lever.co/co/123/apply"
        );

        let ashby_opp = Opportunity::new("Eng", "AshbyCo", SourceKind::Ashby);
        let ashby_snap =
            MockBrowserDriver::default_snapshot_for_url("https://jobs.ashbyhq.com/ashbyco/1");
        let ashby_plan = AshbyAdapter
            .prepare_fill_plan(&ashby_snap, &profile, &[], None, &ashby_opp, &llm)
            .await
            .unwrap();
        assert_eq!(ashby_plan.actions.len(), 3);

        let workable_opp = Opportunity::new("Platform Engineer", "Acme Labs", SourceKind::Workable);
        let workable_snap = MockBrowserDriver::default_snapshot_for_url(
            "https://apply.workable.com/acme/j/SC01/apply",
        );
        let workable_adapter = select_adapter(&SourceKind::Workable, &workable_snap.url).unwrap();
        assert_eq!(workable_adapter.platform(), SourceKind::Workable);
        assert!(
            select_adapter(&SourceKind::Workable, "https://acme.workable.com/j/SC01").is_some()
        );
        let workable_plan = workable_adapter
            .prepare_fill_plan(&workable_snap, &profile, &[], None, &workable_opp, &llm)
            .await
            .unwrap();
        assert_eq!(workable_plan.platform, SourceKind::Workable);
        assert_eq!(workable_plan.actions.len(), 3);
        assert_eq!(
            workable_plan.submit_selector,
            "button[data-ui=\"application-form-submit\"]"
        );
        assert!(workable_plan.missing_questions.is_empty());
    }
}
