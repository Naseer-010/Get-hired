use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::SentMessageRow;

pub struct SentMessageRepo;

impl SentMessageRepo {
    /// Record an outbound email sent via Gmail (or simulated in dry-run).
    #[allow(clippy::too_many_arguments)]
    pub async fn record_sent(
        pool: &Pool<Sqlite>,
        id: &str,
        draft_id: &str,
        opportunity_id: &str,
        contact_id: &str,
        recipient_email: &str,
        gmail_message_id: Option<&str>,
        gmail_thread_id: Option<&str>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            r#"INSERT INTO sent_messages
            (id, draft_id, opportunity_id, contact_id, recipient_email, gmail_message_id, gmail_thread_id)
            SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE NOT EXISTS (SELECT 1 FROM sent_messages WHERE draft_id=?2)"#,
        )
        .bind(id)
        .bind(draft_id)
        .bind(opportunity_id)
        .bind(contact_id)
        .bind(recipient_email)
        .bind(gmail_message_id)
        .bind(gmail_thread_id)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Check whether we have already sent an outreach email to this contact or email address.
    ///
    /// Enforces the "no repeat contact to the same person" safeguard across campaigns.
    pub async fn has_contacted(
        pool: &Pool<Sqlite>,
        contact_id: &str,
        recipient_email: &str,
    ) -> Result<bool, StoreError> {
        let count = sqlx::query_scalar::<_, i64>(
            r#"SELECT COUNT(*) FROM sent_messages
            WHERE contact_id = ?1 OR lower(trim(recipient_email)) = lower(trim(?2))"#,
        )
        .bind(contact_id)
        .bind(recipient_email)
        .fetch_one(pool)
        .await?;
        Ok(count > 0)
    }

    /// Fetch sent messages that have a Gmail thread ID and have not yet received a reply.
    pub async fn awaiting_reply(pool: &Pool<Sqlite>) -> Result<Vec<SentMessageRow>, StoreError> {
        let rows = sqlx::query_as::<_, SentMessageRow>(
            r#"SELECT * FROM sent_messages
            WHERE reply_detected = 0 AND gmail_thread_id IS NOT NULL
            ORDER BY sent_at ASC"#,
        )
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Mark a sent message thread as having received a reply.
    pub async fn mark_reply_detected(
        pool: &Pool<Sqlite>,
        id: &str,
        snippet: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            r#"UPDATE sent_messages
            SET reply_detected = 1, reply_snippet = ?1, reply_detected_at = datetime('now')
            WHERE id = ?2"#,
        )
        .bind(snippet)
        .bind(id)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Resolve the actual campaign thread without a global recent-message window.
    pub async fn thread_for_contact(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
        contact_id: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(sqlx::query_scalar("SELECT gmail_thread_id FROM sent_messages WHERE opportunity_id=? AND contact_id=? AND gmail_thread_id IS NOT NULL ORDER BY sent_at DESC,rowid DESC LIMIT 1")
            .bind(opportunity_id).bind(contact_id).fetch_optional(pool).await?)
    }

    /// Locate the original sent message without truncating older campaigns to a global window.
    pub async fn original_for_contact(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
        contact_id: &str,
    ) -> Result<Option<SentMessageRow>, StoreError> {
        Ok(sqlx::query_as("SELECT * FROM sent_messages WHERE opportunity_id=? AND contact_id=? ORDER BY sent_at ASC,rowid ASC LIMIT 1")
            .bind(opportunity_id).bind(contact_id).fetch_optional(pool).await?)
    }

    /// Return recent sent messages (for daily digest & TUI).
    pub async fn recent(
        pool: &Pool<Sqlite>,
        limit: i64,
    ) -> Result<Vec<SentMessageRow>, StoreError> {
        let rows = sqlx::query_as::<_, SentMessageRow>(
            "SELECT * FROM sent_messages ORDER BY sent_at DESC, rowid DESC LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Count total replies detected.
    pub async fn count_replies(pool: &Pool<Sqlite>) -> Result<i64, StoreError> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM sent_messages WHERE reply_detected = 1",
        )
        .fetch_one(pool)
        .await?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::{ContactRepo, DraftRepo, OpportunityRepo};
    use crate::Database;
    use chrono::Utc;
    use get_hired_core::types::{
        Contact, Draft, DraftStatus, Id, MessageChannel, Opportunity, SourceKind,
    };

    #[tokio::test]
    async fn test_sent_messages_dedupe_and_reply_tracking() {
        let db = Database::in_memory().await.unwrap();
        let opp = Opportunity::new("Rust Eng", "Acme", SourceKind::YcDirectory);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
        let mut contact = Contact::new("Founder");
        contact.email = Some("founder@acme.io".to_string());
        ContactRepo::upsert(db.pool(), &contact).await.unwrap();

        let draft = Draft {
            id: Id::new(),
            opportunity_id: opp.id,
            contact_id: contact.id,
            channel: MessageChannel::Email,
            subject: Some("Hi".to_string()),
            body: "Body".to_string(),
            evidence_refs: vec![],
            hook: None,
            status: DraftStatus::Sent,
            created_at: Utc::now(),
        };
        DraftRepo::insert(db.pool(), &draft).await.unwrap();

        assert!(!SentMessageRepo::has_contacted(
            db.pool(),
            &contact.id.to_string(),
            "founder@acme.io"
        )
        .await
        .unwrap());

        SentMessageRepo::record_sent(
            db.pool(),
            "sent-1",
            &draft.id.to_string(),
            &opp.id.to_string(),
            &contact.id.to_string(),
            "founder@acme.io",
            Some("msg-1"),
            Some("thread-1"),
        )
        .await
        .unwrap();

        assert_eq!(
            SentMessageRepo::thread_for_contact(
                db.pool(),
                &opp.id.to_string(),
                &contact.id.to_string()
            )
            .await
            .unwrap()
            .as_deref(),
            Some("thread-1")
        );
        assert!(SentMessageRepo::thread_for_contact(
            db.pool(),
            "different-opportunity",
            &contact.id.to_string()
        )
        .await
        .unwrap()
        .is_none());
        assert!(
            SentMessageRepo::has_contacted(db.pool(), "other-id", "FOUNDER@ACME.IO")
                .await
                .unwrap()
        );
        assert_eq!(
            SentMessageRepo::awaiting_reply(db.pool())
                .await
                .unwrap()
                .len(),
            1
        );

        SentMessageRepo::mark_reply_detected(db.pool(), "sent-1", "Sounds great, let's chat!")
            .await
            .unwrap();
        assert!(SentMessageRepo::awaiting_reply(db.pool())
            .await
            .unwrap()
            .is_empty());
        assert_eq!(SentMessageRepo::count_replies(db.pool()).await.unwrap(), 1);

        db.close().await;
    }
}
