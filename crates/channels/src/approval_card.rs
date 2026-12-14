//! Telegram approval cards for email drafts, copy-paste DM drafts,
//! filled ATS applications (with screenshots), CAPTCHA handoffs,
//! sensitive answer-bank prompts, and reply alerts.

use get_hired_core::traits::{InlineButton, Outbound, OutboundKind};
use get_hired_core::types::{Application, Contact, Draft, MessageChannel, Opportunity};

use crate::digest::escape_html;

/// Format a draft message as an interactive Telegram approval card.
pub fn format_draft_approval_card(
    draft: &Draft,
    opp: &Opportunity,
    contact: &Contact,
    evidence_claims: &[String],
    coach_tips: &[String],
    dry_run: bool,
) -> Outbound {
    let is_email = draft.channel == MessageChannel::Email;
    let mode_badge = if dry_run {
        "<code>[DRY-RUN]</code> "
    } else {
        ""
    };
    let header = if is_email {
        format!("<b>Email Draft Ready</b> {}", mode_badge)
    } else {
        format!(
            "<b>{} Copy-Paste DM Draft</b> <i>(send manually)</i>",
            escape_html(&draft.channel.to_string())
        )
    };

    let recipient = match draft.channel {
        MessageChannel::Email => format!(
            "{} &lt;{}&gt;",
            escape_html(&contact.name),
            escape_html(contact.email.as_deref().unwrap_or("missing-email"))
        ),
        MessageChannel::LinkedIn => format!(
            "{} ({})",
            escape_html(&contact.name),
            escape_html(contact.linkedin.as_deref().unwrap_or("LinkedIn"))
        ),
        MessageChannel::Twitter => format!(
            "{} ({})",
            escape_html(&contact.name),
            escape_html(contact.twitter.as_deref().unwrap_or("X/Twitter"))
        ),
        _ => escape_html(&contact.name),
    };

    let mut text = format!(
        "{}\n<b>Company:</b> {} ({})\n<b>To:</b> {}\n",
        header,
        escape_html(&opp.company),
        escape_html(&opp.title),
        recipient
    );

    if let Some(ref subj) = draft.subject {
        text.push_str(&format!("<b>Subject:</b> {}\n", escape_html(subj)));
    }
    if let Some(ref hook) = draft.hook {
        text.push_str(&format!("<b>Hook:</b> <i>{}</i>\n", escape_html(hook)));
    }

    text.push('\n');
    if is_email {
        text.push_str(&escape_html(&draft.body));
    } else {
        text.push_str(&format!("<pre>{}</pre>", escape_html(&draft.body)));
    }
    text.push('\n');

    if !evidence_claims.is_empty() {
        text.push_str("\n<b>Grounded Evidence:</b>\n");
        for claim in evidence_claims.iter().take(3) {
            text.push_str(&format!("• {}\n", escape_html(claim)));
        }
    }

    if !coach_tips.is_empty() {
        text.push_str("\n<b>Coach Tips:</b>\n");
        for tip in coach_tips.iter().take(2) {
            text.push_str(&format!("• {}\n", escape_html(tip)));
        }
    }

    let id_str = draft.id.to_string();
    let approve_label = match (is_email, dry_run) {
        (true, true) => "Simulate approval",
        (true, false) => "Approve & Send",
        (false, _) => "Manual delivery help",
    };

    Outbound {
        kind: OutboundKind::ApprovalRequest,
        text,
        buttons: vec![
            InlineButton {
                label: approve_label.to_string(),
                callback_data: if is_email {
                    format!("approve:{}:{}", id_str, draft.review_card_token(dry_run))
                } else {
                    format!("manual_dm:{}", id_str)
                },
            },
            InlineButton {
                label: "Edit".to_string(),
                callback_data: format!("edit:{}", id_str),
            },
            InlineButton {
                label: "Skip".to_string(),
                callback_data: format!("skip:{}", id_str),
            },
        ],
        metadata: Some(serde_json::json!({
            "draft_id": id_str,
            "channel": draft.channel.as_str(),
        })),
    }
}

/// Format an interactive Telegram approval card for a filled ATS job application (with screenshot).
pub fn format_application_approval_card(
    app: &Application,
    opp: &Opportunity,
    coach_tips: &[String],
    dry_run: bool,
) -> Outbound {
    let badge = if dry_run {
        "<code>[DRY-RUN]</code> "
    } else {
        ""
    };
    let mut text = format!(
        "<b>Application Filled ({})</b> {}\n<b>Company:</b> {} — {}\n",
        escape_html(&app.platform.to_string()),
        badge,
        escape_html(&opp.company),
        escape_html(&opp.title),
    );
    if let Some(ref url) = opp.url {
        text.push_str(&format!(
            "<a href=\"{}\">Job posting</a>\n",
            escape_html(url)
        ));
    }

    if let Some(serde_json::Value::Object(map)) = &app.form_data {
        let fields: Vec<_> = map
            .iter()
            .filter(|(k, _)| !k.starts_with("__"))
            .take(6)
            .collect();
        if !fields.is_empty() {
            text.push_str("\n<b>Filled Fields:</b>\n");
            for (k, v) in fields {
                let val_str = v.as_str().unwrap_or("-");
                let short = if val_str.chars().count() > 80 {
                    format!("{}...", val_str.chars().take(77).collect::<String>())
                } else {
                    val_str.to_string()
                };
                text.push_str(&format!(
                    "• <b>{}:</b> {}\n",
                    escape_html(k),
                    escape_html(&short)
                ));
            }
        }
    }

    if !coach_tips.is_empty() {
        text.push_str("\n<b>Coach Tips:</b>\n");
        for tip in coach_tips.iter().take(2) {
            text.push_str(&format!("• {}\n", escape_html(tip)));
        }
    }

    let app_id = app.id.to_string();
    Outbound {
        kind: OutboundKind::ApprovalRequest,
        text,
        buttons: vec![
            InlineButton {
                label: "Approve & Submit".to_string(),
                callback_data: format!("approve_app:{}", app_id),
            },
            InlineButton {
                label: "Skip".to_string(),
                callback_data: format!("skip_app:{}", app_id),
            },
        ],
        metadata: Some(serde_json::json!({
            "application_id": app_id,
            "platform": app.platform.to_string(),
            "screenshot_path": app.screenshot_path,
        })),
    }
}

/// Format a CAPTCHA handoff alert (pauses the application and lets the user finish manually).
pub fn format_captcha_alert(
    app: &Application,
    opp: &Opportunity,
    screenshot_path: Option<&str>,
) -> Outbound {
    let url = opp.url.as_deref().unwrap_or("(no url)");
    let app_id = app.id.to_string();
    Outbound {
        kind: OutboundKind::CaptchaAlert,
        text: format!(
            "<b>CAPTCHA Detected — Paused for Human Review</b>\n\
             <b>Company:</b> {} — {}\n\
             <b>Platform:</b> {}\n\
             <b>URL:</b> <a href=\"{}\">Open application in browser</a>\n\n\
             Solve & submit manually if desired, then tap <b>Mark Submitted</b> or <b>Skip</b>.",
            escape_html(&opp.company),
            escape_html(&opp.title),
            escape_html(&app.platform.to_string()),
            escape_html(url),
        ),
        buttons: vec![
            InlineButton {
                label: "Mark Submitted".to_string(),
                callback_data: format!("complete_app:{}", app_id),
            },
            InlineButton {
                label: "Skip".to_string(),
                callback_data: format!("skip_app:{}", app_id),
            },
        ],
        metadata: Some(serde_json::json!({
            "application_id": app_id,
            "screenshot_path": screenshot_path,
            "captcha": true,
        })),
    }
}

/// Format a one-time Telegram question prompt for sensitive/unknown application fields.
pub fn format_question_prompt(
    app: &Application,
    opp: &Opportunity,
    question: &str,
    options: &[String],
    is_sensitive: bool,
) -> Outbound {
    let mut text = format!(
        "<b>Application Question Needs Your Answer</b>\n\
         <b>Company:</b> {} — {}\n\
         <b>Sensitive:</b> {} (will be saved to your Answer Bank so you aren't asked twice)\n\n\
         <b>Question:</b> {}\n",
        escape_html(&opp.company),
        escape_html(&opp.title),
        if is_sensitive { "yes" } else { "no" },
        escape_html(question),
    );
    if !options.is_empty() {
        let preview: Vec<String> = options.iter().take(8).map(|o| escape_html(o)).collect();
        text.push_str(&format!("<b>Options:</b> {}\n", preview.join(" | ")));
    }
    text.push_str("\nReply with your answer directly in chat (or /cancel).");

    Outbound {
        kind: OutboundKind::ApprovalRequest,
        text,
        buttons: vec![InlineButton {
            label: "Skip Application".to_string(),
            callback_data: format!("skip_app:{}", app.id),
        }],
        metadata: Some(serde_json::json!({
            "pending_question_app_id": app.id.to_string(),
            "question_pattern": question,
            "is_sensitive": is_sensitive,
        })),
    }
}

/// Format an immediate Telegram notification when an email thread receives a reply.
pub fn format_reply_alert(
    company: &str,
    contact_name: &str,
    recipient_email: &str,
    snippet: &str,
) -> Outbound {
    Outbound {
        kind: OutboundKind::StatusUpdate,
        text: format!(
            "<b>Reply Detected!</b>\n\
             <b>Company:</b> {}\n\
             <b>From:</b> {} &lt;{}&gt;\n\n\
             <i>{}</i>",
            escape_html(company),
            escape_html(contact_name),
            escape_html(recipient_email),
            escape_html(snippet)
        ),
        buttons: vec![],
        metadata: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use get_hired_core::types::{ApplicationStatus, DraftStatus, Id, SourceKind};

    #[test]
    fn test_email_dm_and_application_approval_cards() {
        let mut opp = Opportunity::new("Founding Eng", "HyperionDB", SourceKind::Greenhouse);
        opp.url = Some("https://boards.greenhouse.io/hyperion/jobs/1".to_string());
        let mut contact = Contact::new("Alex");
        contact.email = Some("alex@hyperiondb.dev".to_string());

        let email_draft = Draft {
            id: Id::new(),
            opportunity_id: opp.id,
            contact_id: contact.id,
            channel: MessageChannel::Email,
            subject: Some("HyperionDB storage".to_string()),
            body: "Hi Alex, loved your benchmark.".to_string(),
            evidence_refs: vec![],
            hook: Some("Storage benchmark".to_string()),
            status: DraftStatus::PendingApproval,
            created_at: Utc::now(),
        };

        let card = format_draft_approval_card(
            &email_draft,
            &opp,
            &contact,
            &["Built distributed-cache".to_string()],
            &[],
            true,
        );
        assert_eq!(card.buttons.len(), 3);
        assert_eq!(card.buttons[0].label, "Simulate approval");
        assert!(card.buttons[0].callback_data.len() <= 64);

        let app = Application {
            id: Id::new(),
            opportunity_id: opp.id,
            platform: SourceKind::Greenhouse,
            status: ApplicationStatus::PendingApproval,
            form_data: Some(serde_json::json!({"First Name": "Ada", "Email": "ada@example.com"})),
            screenshot_path: Some("screenshots/test.png".to_string()),
            submitted_at: None,
            created_at: Utc::now(),
        };
        let app_card = format_application_approval_card(&app, &opp, &[], true);
        assert_eq!(app_card.buttons[0].label, "Approve & Submit");
        assert!(app_card.text.contains("First Name"));
        assert_eq!(
            app_card.metadata.as_ref().unwrap()["screenshot_path"].as_str(),
            Some("screenshots/test.png")
        );

        let captcha = format_captcha_alert(&app, &opp, Some("screenshots/cap.png"));
        assert!(matches!(captcha.kind, OutboundKind::CaptchaAlert));
        assert!(captcha.text.contains("CAPTCHA Detected"));
    }

    #[test]
    fn test_application_approval_card_filters_internal_keys() {
        let opp = Opportunity::new("Founding Eng", "HyperionDB", SourceKind::Greenhouse);
        let app = Application {
            id: Id::new(),
            opportunity_id: opp.id,
            platform: SourceKind::Greenhouse,
            status: ApplicationStatus::PendingApproval,
            form_data: Some(serde_json::json!({
                "__submit_selector": "button[type=submit]",
                "__apply_url": "https://boards.greenhouse.io/hyperion/jobs/1",
                "First Name": "Ada",
                "Email": "ada@example.com",
                "Phone": "555-0100",
                "Location": "SF",
                "LinkedIn": "https://linkedin.com/in/ada",
                "GitHub": "https://github.com/ada",
            })),
            screenshot_path: None,
            submitted_at: None,
            created_at: Utc::now(),
        };

        let card = format_application_approval_card(&app, &opp, &[], false);
        assert!(!card.text.contains("__submit_selector"));
        assert!(!card.text.contains("__apply_url"));
        assert!(card.text.contains("Filled Fields:"));
        assert!(card.text.contains("First Name"));
        assert!(card.text.contains("GitHub"));

        let internal_only_app = Application {
            form_data: Some(serde_json::json!({
                "__submit_selector": "button[type=submit]",
                "__apply_url": "https://example.com",
            })),
            ..app
        };
        let internal_only_card =
            format_application_approval_card(&internal_only_app, &opp, &[], false);
        assert!(!internal_only_card.text.contains("Filled Fields:"));
        assert!(!internal_only_card.text.contains("__submit_selector"));
        assert!(!internal_only_card.text.contains("__apply_url"));
    }
}
