//! Telegram approval cards for email drafts, copy-paste DM drafts, and reply alerts.

use get_hired_core::traits::{InlineButton, Outbound, OutboundKind};
use get_hired_core::types::{Contact, Draft, MessageChannel, Opportunity};

use crate::digest::escape_html;

/// Format a draft message as an interactive Telegram approval card.
///
/// - For [`MessageChannel::Email`]: attaches `Approve & Send`, `Edit`, and `Skip` buttons.
/// - For [`MessageChannel::LinkedIn`] / [`MessageChannel::Twitter`]: formats a copy-paste
///   DM block (since DM automation risks account bans) with `Mark Sent`, `Edit`, and `Skip`.
pub fn format_draft_approval_card(
    draft: &Draft,
    opp: &Opportunity,
    contact: &Contact,
    evidence_claims: &[String],
    coach_tips: &[String],
    dry_run: bool,
) -> Outbound {
    let is_email = draft.channel == MessageChannel::Email;
    let mode_badge = if dry_run { "<code>[DRY-RUN]</code> " } else { "" };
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
        // Put DM text in <pre> so user can copy-paste in one tap on Telegram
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
    let approve_label = if is_email {
        "Approve & Send"
    } else {
        "Mark Sent"
    };

    Outbound {
        kind: OutboundKind::ApprovalRequest,
        text,
        buttons: vec![
            InlineButton {
                label: approve_label.to_string(),
                callback_data: format!("approve:{}", id_str),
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
    use get_hired_core::types::{DraftStatus, Id, SourceKind};

    #[test]
    fn test_email_and_dm_approval_cards() {
        let opp = Opportunity::new("Founding Eng", "HyperionDB", SourceKind::YcDirectory);
        let mut contact = Contact::new("Alex");
        contact.email = Some("alex@hyperiondb.dev".to_string());
        contact.linkedin = Some("https://linkedin.com/in/alex".to_string());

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
        assert_eq!(card.buttons[0].label, "Approve & Send");
        assert!(card.text.contains("[DRY-RUN]"));

        let mut dm_draft = email_draft.clone();
        dm_draft.channel = MessageChannel::LinkedIn;
        dm_draft.subject = None;
        let dm_card = format_draft_approval_card(&dm_draft, &opp, &contact, &[], &[], false);
        assert_eq!(dm_card.buttons[0].label, "Mark Sent");
        assert!(dm_card.text.contains("<pre>Hi Alex, loved your benchmark.</pre>"));
    }
}
