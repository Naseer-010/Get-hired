//! Type-safe application submission gated by `Approved<SubmitRequest>`.

use serde::{Deserialize, Serialize};
use tracing::info;

use get_hired_core::approval::Approved;
use get_hired_core::types::Id;

use crate::browser::{BrowserDriver, SubmitOutcome};

/// Payload required by [`submit_application`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmitRequest {
    pub application_id: Id,
    pub opportunity_id: Id,
    pub company: String,
    pub title: String,
    pub url: String,
    pub submit_selector: String,
    pub screenshot_dir: String,
    /// Token returned when this exact application was prepared for review.
    #[serde(default)]
    pub review_token: Option<String>,
}

/// Submit an ATS job application using the browser driver.
///
/// Requires an [`Approved<SubmitRequest>`] token minted by [`get_hired_core::ApprovalGate`].
/// Skipping the approval gate is a compile-time error.
/// Under dry-run mode (`approved.is_dry_run()`), simulates submission without clicking Submit.
pub async fn submit_application(
    driver: &dyn BrowserDriver,
    approved: Approved<SubmitRequest>,
) -> anyhow::Result<SubmitOutcome> {
    let dry_run = approved.is_dry_run();
    let req = approved.into_inner();

    if dry_run {
        info!(
            company = %req.company,
            title = %req.title,
            app_id = %req.application_id,
            "[DRY-RUN] Simulated ATS application submission"
        );
        return Ok(SubmitOutcome {
            submitted: true,
            confirmation_text: Some("[DRY-RUN] Simulated application submission".to_string()),
            captcha_detected: false,
            screenshot_path: None,
        });
    }

    driver
        .submit_reviewed_form(
            &req.submit_selector,
            &req.screenshot_dir,
            &req.application_id.to_string(),
            req.review_token.as_deref(),
        )
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::MockBrowserDriver;
    use get_hired_core::approval::{ApprovalDecision, ApprovalGate};

    #[tokio::test]
    async fn test_submit_application_enforces_approval_and_dry_run() {
        let driver = MockBrowserDriver::new();
        let req = SubmitRequest {
            application_id: Id::new(),
            opportunity_id: Id::new(),
            company: "Stripe".to_string(),
            title: "Rust Engineer".to_string(),
            url: "https://boards.greenhouse.io/stripe/jobs/1".to_string(),
            submit_selector: "#submit_app".to_string(),
            screenshot_dir: std::env::temp_dir().to_string_lossy().to_string(),
            review_token: None,
        };

        // Dry-run approval does not invoke browser submit_form
        let dry_gate = ApprovalGate::new(true);
        let dry_token = dry_gate
            .mint(
                req.clone(),
                ApprovalDecision::Human {
                    approver: "tg:1".to_string(),
                    channel: "telegram".to_string(),
                },
            )
            .unwrap();
        let res_dry = submit_application(&driver, dry_token).await.unwrap();
        assert!(res_dry.submitted);
        assert!(driver.submitted_selectors().is_empty());

        // Live approval invokes browser submit_form
        let live_gate = ApprovalGate::new(false);
        let live_token = live_gate
            .mint(
                req,
                ApprovalDecision::Human {
                    approver: "tg:1".to_string(),
                    channel: "telegram".to_string(),
                },
            )
            .unwrap();
        let res_live = submit_application(&driver, live_token).await.unwrap();
        assert!(res_live.submitted);
        assert_eq!(
            driver.submitted_selectors(),
            vec!["#submit_app".to_string()]
        );
    }
}
