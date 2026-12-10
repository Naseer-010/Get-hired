//! Telegram daily digest formatter.
//!
//! Renders top scored & researched opportunities, company dossier hooks,
//! Selection Coach hook tips, and Goal 3 outreach/reply status into clean
//! HTML messages bounded under Telegram's 4096-character limit.

use get_hired_core::traits::{InlineButton, Outbound, OutboundKind};
use get_hired_core::types::{Contact, Dossier, Opportunity};

const TELEGRAM_MAX_CHARS: usize = 3900;

/// One opportunity card in a daily digest.
#[derive(Debug, Clone)]
pub struct DigestItem {
    pub opportunity: Opportunity,
    pub dossier: Option<Dossier>,
    pub contacts: Vec<Contact>,
    pub coach_tips: Vec<String>,
}

/// Outreach tracking & reply summary appended to the daily digest.
#[derive(Debug, Clone, Default)]
pub struct OutreachStatusSummary {
    pub emails_sent_today: i64,
    pub total_replies: i64,
    pub pending_approvals: usize,
    pub scheduled_followups: usize,
    pub recent_replies: Vec<(String, String)>, // (recipient_email, snippet)
}

/// Escape special HTML characters for Telegram `ParseMode::Html`.
pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Format a batch of [`DigestItem`]s into Telegram [`Outbound`] digest messages.
pub fn format_digest_messages(items: &[DigestItem], dry_run: bool) -> Vec<Outbound> {
    format_digest_with_status(items, None, dry_run)
}

/// Format a batch of [`DigestItem`]s plus optional [`OutreachStatusSummary`] into Telegram [`Outbound`] messages.
pub fn format_digest_with_status(
    items: &[DigestItem],
    status: Option<&OutreachStatusSummary>,
    dry_run: bool,
) -> Vec<Outbound> {
    let status_block = status.map(format_status_block).unwrap_or_default();

    if items.is_empty() {
        return vec![Outbound {
            kind: OutboundKind::Digest,
            text: format!(
                "<b>get-hired Daily Digest</b> {}\n\nNo new opportunities above your score threshold today.{}",
                if dry_run { "<code>[DRY-RUN]</code>" } else { "" },
                status_block
            ),
            buttons: vec![],
            metadata: None,
        }];
    }

    let header = format!(
        "<b>get-hired Daily Digest</b> {}\n<i>{} high-signal opportunities</i>\n",
        if dry_run {
            "<code>[DRY-RUN]</code>"
        } else {
            ""
        },
        items.len()
    );

    let mut messages = Vec::new();
    let mut current = header;

    for (idx, item) in items.iter().enumerate() {
        let card = format_card(idx + 1, item);
        if current.len() + card.len() > TELEGRAM_MAX_CHARS && !current.is_empty() {
            messages.push(Outbound {
                kind: OutboundKind::Digest,
                text: current,
                buttons: vec![],
                metadata: None,
            });
            current = String::new();
        }
        current.push_str(&card);
    }

    if !status_block.is_empty() {
        if current.len() + status_block.len() > TELEGRAM_MAX_CHARS && !current.is_empty() {
            messages.push(Outbound {
                kind: OutboundKind::Digest,
                text: current,
                buttons: vec![],
                metadata: None,
            });
            current = status_block;
        } else {
            current.push_str(&status_block);
        }
    }

    if !current.is_empty() {
        messages.push(Outbound {
            kind: OutboundKind::Digest,
            text: current,
            buttons: vec![
                InlineButton {
                    label: "Pause Pipeline".to_string(),
                    callback_data: "cmd:pause".to_string(),
                },
                InlineButton {
                    label: "Refresh Status".to_string(),
                    callback_data: "cmd:status".to_string(),
                },
            ],
            metadata: None,
        });
    }

    messages
}

fn format_status_block(s: &OutreachStatusSummary) -> String {
    let mut out = format!(
        "\n<b>Outreach Status</b>\nSent today: {} | Replies: {} | Pending drafts: {} | Follow-ups queued: {}\n",
        s.emails_sent_today, s.total_replies, s.pending_approvals, s.scheduled_followups
    );
    if !s.recent_replies.is_empty() {
        out.push_str("<b>Recent Replies:</b>\n");
        for (email, snippet) in s.recent_replies.iter().take(3) {
            out.push_str(&format!(
                "• <code>{}</code>: <i>{}</i>\n",
                escape_html(email),
                escape_html(snippet)
            ));
        }
    }
    out
}

fn format_card(rank: usize, item: &DigestItem) -> String {
    let opp = &item.opportunity;
    let score_pct = opp
        .score
        .map(|s| format!("{:.0}%", s * 100.0))
        .unwrap_or_else(|| "N/A".to_string());

    let mut out = format!(
        "\n<b>{}. {}</b> — <b>{}</b>\n",
        rank,
        escape_html(&opp.company),
        escape_html(&opp.title)
    );
    out.push_str(&format!(
        "Score: <b>{}</b> | Source: <code>{}</code>",
        score_pct,
        escape_html(&opp.source.to_string())
    ));
    if let Some(ref loc) = opp.location {
        out.push_str(&format!(" | {}", escape_html(loc)));
    }
    out.push('\n');

    if let Some(ref url) = opp.url {
        out.push_str(&format!(
            "<a href=\"{}\">Open listing / site</a>\n",
            escape_html(url)
        ));
    }

    if !opp.score_reasons.is_empty() {
        let reasons: Vec<String> = opp
            .score_reasons
            .iter()
            .take(3)
            .map(|r| escape_html(r))
            .collect();
        out.push_str(&format!("Fit: {}\n", reasons.join("; ")));
    }

    if let Some(ref dossier) = item.dossier {
        if let Some(ref hook) = dossier.hook {
            out.push_str(&format!("Hook: <i>{}</i>\n", escape_html(hook)));
        }
        if !dossier.tech_stack.is_empty() {
            out.push_str(&format!(
                "Stack: <code>{}</code>\n",
                escape_html(&dossier.tech_stack.join(", "))
            ));
        }
    }

    if !item.contacts.is_empty() {
        let names: Vec<String> = item
            .contacts
            .iter()
            .take(2)
            .map(|c| {
                let mut label = escape_html(&c.name);
                if let Some(ref role) = c.role {
                    label.push_str(&format!(" ({})", escape_html(role)));
                }
                label
            })
            .collect();
        out.push_str(&format!("Contacts: {}\n", names.join(", ")));
    }

    if !item.coach_tips.is_empty() {
        for tip in item.coach_tips.iter().take(2) {
            out.push_str(&format!("Tip: {}\n", escape_html(tip)));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use get_hired_core::types::SourceKind;

    #[test]
    fn test_format_digest_messages_escapes_html_and_respects_size() {
        let mut opp = Opportunity::new(
            "Rust <Systems> Engineer",
            "Acme & Co",
            SourceKind::YcDirectory,
        );
        opp.score = Some(0.92);
        opp.score_reasons = vec!["Strong Rust fit".to_string()];
        opp.url = Some("https://acme.example".to_string());

        let dossier = Dossier {
            opportunity_id: opp.id,
            company_summary: Some("Fast infra".to_string()),
            founder_bios: vec![],
            recent_news: vec![],
            tech_stack: vec!["Rust".to_string(), "SQLite".to_string()],
            hook: Some("Launched v2 engine".to_string()),
            raw_sources: vec![],
            created_at: Utc::now(),
        };

        let items = vec![DigestItem {
            opportunity: opp,
            dossier: Some(dossier),
            contacts: vec![],
            coach_tips: vec!["Lead with distributed-cache project".to_string()],
        }];

        let status = OutreachStatusSummary {
            emails_sent_today: 4,
            total_replies: 1,
            pending_approvals: 2,
            scheduled_followups: 3,
            recent_replies: vec![("cto@acme.io".to_string(), "Interested!".to_string())],
        };

        let msgs = format_digest_with_status(&items, Some(&status), true);
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].text.contains("Acme &amp; Co"));
        assert!(msgs[0].text.contains("Sent today: 4 | Replies: 1"));
        assert!(msgs[0].text.contains("cto@acme.io"));
    }
}
