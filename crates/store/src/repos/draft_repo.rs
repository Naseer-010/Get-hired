use chrono::{DateTime, Utc};
use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::DraftRow;
use get_hired_core::types::{Draft, DraftStatus, Id, MessageChannel};

pub struct DraftRepo;

impl DraftRepo {
    /// Insert a new outreach draft.
    pub async fn insert(pool: &Pool<Sqlite>, draft: &Draft) -> Result<(), StoreError> {
        let evidence_refs = serde_json::to_string(
            &draft
                .evidence_refs
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>(),
        )?;

        sqlx::query(
            r#"INSERT INTO drafts
            (id, opportunity_id, contact_id, channel, subject, body, evidence_refs, hook, status, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"#,
        )
        .bind(draft.id.to_string())
        .bind(draft.opportunity_id.to_string())
        .bind(draft.contact_id.to_string())
        .bind(draft.channel.as_str())
        .bind(&draft.subject)
        .bind(&draft.body)
        .bind(&evidence_refs)
        .bind(&draft.hook)
        .bind(draft.status.as_str())
        .bind(draft.created_at.to_rfc3339())
        .execute(pool)
        .await?;

        Ok(())
    }

    /// Fetch a single draft by ID.
    pub async fn get_by_id(pool: &Pool<Sqlite>, id: &str) -> Result<Draft, StoreError> {
        let row = sqlx::query_as::<_, DraftRow>("SELECT * FROM drafts WHERE id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| StoreError::NotFound(format!("Draft {} not found", id)))?;
        Self::row_to_domain(&row)
    }

    /// Find drafts by status (FIFO).
    pub async fn by_status(
        pool: &Pool<Sqlite>,
        status: DraftStatus,
        limit: i64,
    ) -> Result<Vec<Draft>, StoreError> {
        let rows = sqlx::query_as::<_, DraftRow>(
            "SELECT * FROM drafts WHERE status = ?1 ORDER BY rowid ASC LIMIT ?2",
        )
        .bind(status.as_str())
        .bind(limit)
        .fetch_all(pool)
        .await?;

        rows.iter().map(Self::row_to_domain).collect()
    }

    /// Fetch recent drafts across all statuses.
    pub async fn recent(pool: &Pool<Sqlite>, limit: i64) -> Result<Vec<DraftRow>, StoreError> {
        let rows = sqlx::query_as::<_, DraftRow>(
            "SELECT * FROM drafts ORDER BY rowid DESC LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Fetch all drafts linked to an opportunity.
    pub async fn for_opportunity(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
    ) -> Result<Vec<Draft>, StoreError> {
        let rows = sqlx::query_as::<_, DraftRow>(
            "SELECT * FROM drafts WHERE opportunity_id = ?1 ORDER BY rowid ASC",
        )
        .bind(opportunity_id)
        .fetch_all(pool)
        .await?;

        rows.iter().map(Self::row_to_domain).collect()
    }

    /// Update a draft's status.
    pub async fn update_status(
        pool: &Pool<Sqlite>,
        id: &str,
        status: DraftStatus,
    ) -> Result<(), StoreError> {
        let result = sqlx::query("UPDATE drafts SET status = ?1 WHERE id = ?2")
            .bind(status.as_str())
            .bind(id)
            .execute(pool)
            .await?;

        if result.rows_affected() == 0 {
            return Err(StoreError::NotFound(format!("Draft {} not found", id)));
        }
        Ok(())
    }

    /// Update a draft's body (and optional subject) along with its status.
    pub async fn update_body_and_status(
        pool: &Pool<Sqlite>,
        id: &str,
        subject: Option<&str>,
        body: &str,
        status: DraftStatus,
    ) -> Result<(), StoreError> {
        let result = sqlx::query(
            "UPDATE drafts SET subject = COALESCE(?1, subject), body = ?2, status = ?3 WHERE id = ?4",
        )
        .bind(subject)
        .bind(body)
        .bind(status.as_str())
        .bind(id)
        .execute(pool)
        .await?;

        if result.rows_affected() == 0 {
            return Err(StoreError::NotFound(format!("Draft {} not found", id)));
        }
        Ok(())
    }

    pub fn row_to_domain(row: &DraftRow) -> Result<Draft, StoreError> {
        let id = uuid::Uuid::parse_str(&row.id)
            .map(Id)
            .unwrap_or_else(|_| Id::new());
        let opportunity_id = uuid::Uuid::parse_str(&row.opportunity_id)
            .map(Id)
            .unwrap_or_else(|_| Id::new());
        let contact_id = uuid::Uuid::parse_str(&row.contact_id)
            .map(Id)
            .unwrap_or_else(|_| Id::new());
        let channel = match row.channel.trim_matches('"') {
            "email" => MessageChannel::Email,
            "linkedin" => MessageChannel::LinkedIn,
            "twitter" => MessageChannel::Twitter,
            "telegram" => MessageChannel::Telegram,
            _ => MessageChannel::Custom,
        };
        let status = match row.status.trim_matches('"') {
            "generated" => DraftStatus::Generated,
            "pending_approval" => DraftStatus::PendingApproval,
            "approved" => DraftStatus::Approved,
            "sent" => DraftStatus::Sent,
            "edited" => DraftStatus::Edited,
            "skipped" => DraftStatus::Skipped,
            _ => DraftStatus::Generated,
        };
        let evidence_ref_strs: Vec<String> = row
            .evidence_refs
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        let evidence_refs = evidence_ref_strs
            .into_iter()
            .filter_map(|s| uuid::Uuid::parse_str(&s).ok().map(Id))
            .collect();
        let created_at = DateTime::parse_from_rfc3339(&row.created_at)
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());

        Ok(Draft {
            id,
            opportunity_id,
            contact_id,
            channel,
            subject: row.subject.clone(),
            body: row.body.clone(),
            evidence_refs,
            hook: row.hook.clone(),
            status,
            created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::{ContactRepo, OpportunityRepo};
    use crate::Database;
    use get_hired_core::types::{Contact, Opportunity, SourceKind};

    #[tokio::test]
    async fn test_draft_crud_and_edit() {
        let db = Database::in_memory().await.unwrap();
        let opp = Opportunity::new("Rust Eng", "Acme", SourceKind::YcDirectory);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
        let contact = Contact::new("Founder");
        ContactRepo::upsert(db.pool(), &contact).await.unwrap();

        let ev_id = Id::new();
        let draft = Draft {
            id: Id::new(),
            opportunity_id: opp.id,
            contact_id: contact.id,
            channel: MessageChannel::Email,
            subject: Some("Quick note on Acme".to_string()),
            body: "Hi Founder, loved your Rust post.".to_string(),
            evidence_refs: vec![ev_id],
            hook: Some("Rust post".to_string()),
            status: DraftStatus::PendingApproval,
            created_at: Utc::now(),
        };

        DraftRepo::insert(db.pool(), &draft).await.unwrap();
        let pending = DraftRepo::by_status(db.pool(), DraftStatus::PendingApproval, 10)
            .await
            .unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].evidence_refs, vec![ev_id]);

        DraftRepo::update_body_and_status(
            db.pool(),
            &draft.id.to_string(),
            None,
            "Edited body",
            DraftStatus::PendingApproval,
        )
        .await
        .unwrap();
        let reloaded = DraftRepo::get_by_id(db.pool(), &draft.id.to_string())
            .await
            .unwrap();
        assert_eq!(reloaded.body, "Edited body");

        DraftRepo::update_status(db.pool(), &draft.id.to_string(), DraftStatus::Sent)
            .await
            .unwrap();
        assert_eq!(
            DraftRepo::get_by_id(db.pool(), &draft.id.to_string())
                .await
                .unwrap()
                .status,
            DraftStatus::Sent
        );

        db.close().await;
    }
}
