use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::FollowupRow;

pub struct FollowupRepo;

impl FollowupRepo {
    /// Schedule a follow-up message for a draft + contact.
    pub async fn schedule(
        pool: &Pool<Sqlite>,
        id: &str,
        draft_id: &str,
        contact_id: &str,
        followup_number: i32,
        scheduled_at_rfc3339: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            r#"INSERT INTO followups
            (id, draft_id, contact_id, followup_number, scheduled_at, status)
            SELECT ?1, ?2, ?3, ?4, ?5, 'scheduled' WHERE NOT EXISTS (SELECT 1 FROM followups WHERE draft_id=?2 AND contact_id=?3 AND followup_number=?4)"#,
        )
        .bind(id)
        .bind(draft_id)
        .bind(contact_id)
        .bind(followup_number)
        .bind(scheduled_at_rfc3339)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Return all scheduled follow-ups whose `scheduled_at` timestamp has arrived.
    pub async fn due(pool: &Pool<Sqlite>) -> Result<Vec<FollowupRow>, StoreError> {
        let rows = sqlx::query_as::<_, FollowupRow>(
            r#"SELECT * FROM followups
            WHERE status = 'scheduled'
              AND datetime(scheduled_at) <= datetime('now')
            ORDER BY scheduled_at ASC"#,
        )
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Mark a follow-up as sent.
    pub async fn mark_sent(pool: &Pool<Sqlite>, id: &str) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE followups SET status = 'sent', sent_at = datetime('now') WHERE id = ?1",
        )
        .bind(id)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Cancel all pending scheduled follow-ups for a draft (e.g. once a reply is detected).
    pub async fn cancel_for_draft(pool: &Pool<Sqlite>, draft_id: &str) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE followups SET status = 'cancelled' WHERE draft_id = ?1 AND status = 'scheduled'",
        )
        .bind(draft_id)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Fetch recent follow-ups (for status/TUI reporting).
    pub async fn recent(pool: &Pool<Sqlite>, limit: i64) -> Result<Vec<FollowupRow>, StoreError> {
        let rows = sqlx::query_as::<_, FollowupRow>(
            "SELECT * FROM followups ORDER BY scheduled_at DESC LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(pool)
        .await?;
        Ok(rows)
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
    async fn test_followup_schedule_due_and_cancel() {
        let db = Database::in_memory().await.unwrap();
        let opp = Opportunity::new("Rust Eng", "Acme", SourceKind::YcDirectory);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
        let contact = Contact::new("Founder");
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

        // Due in the past
        FollowupRepo::schedule(
            db.pool(),
            "fu-1",
            &draft.id.to_string(),
            &contact.id.to_string(),
            1,
            "2020-01-01T00:00:00Z",
        )
        .await
        .unwrap();

        let due = FollowupRepo::due(db.pool()).await.unwrap();
        assert_eq!(due.len(), 1);

        FollowupRepo::cancel_for_draft(db.pool(), &draft.id.to_string())
            .await
            .unwrap();
        assert!(FollowupRepo::due(db.pool()).await.unwrap().is_empty());

        db.close().await;
    }
}
