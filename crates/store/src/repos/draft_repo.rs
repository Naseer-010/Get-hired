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

    /// Replace an unsent draft and invalidate its old approval as one database commit.
    pub async fn replace_pending(
        pool: &Pool<Sqlite>,
        old_id: &str,
        draft: &Draft,
    ) -> Result<(), StoreError> {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        let changed = sqlx::query(
            "UPDATE drafts SET status='skipped' WHERE id=? AND status NOT IN ('sent','skipped')",
        )
        .bind(old_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(StoreError::NotFound("Draft is no longer pending".into()));
        }
        sqlx::query("INSERT INTO drafts(id,opportunity_id,contact_id,channel,subject,body,evidence_refs,hook,status,created_at) VALUES(?,?,?,?,?,?,?,?,?,?)")
            .bind(draft.id.to_string()).bind(draft.opportunity_id.to_string()).bind(draft.contact_id.to_string())
            .bind(draft.channel.as_str()).bind(&draft.subject).bind(&draft.body)
            .bind(serde_json::to_string(&draft.evidence_refs.iter().map(ToString::to_string).collect::<Vec<_>>())?)
            .bind(&draft.hook).bind(draft.status.as_str()).bind(draft.created_at.to_rfc3339()).execute(&mut *tx).await?;
        tx.commit().await?;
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

    /// Filter delivered cards before limiting the queue, so large pending backlogs make progress.
    pub async fn unnotified(
        pool: &Pool<Sqlite>,
        status: DraftStatus,
        dry_run: bool,
        limit: i64,
    ) -> Result<Vec<Draft>, StoreError> {
        let rows=sqlx::query_as::<_,DraftRow>("SELECT d.* FROM drafts d WHERE d.status=? AND NOT EXISTS(SELECT 1 FROM monitor_state m WHERE m.key='notified:d:'||d.id||':'||?) ORDER BY d.rowid ASC LIMIT ?")
            .bind(status.as_str()).bind(dry_run.to_string()).bind(limit).fetch_all(pool).await?;
        rows.iter().map(Self::row_to_domain).collect()
    }

    /// Fetch recent drafts across all statuses.
    pub async fn recent(pool: &Pool<Sqlite>, limit: i64) -> Result<Vec<DraftRow>, StoreError> {
        let rows =
            sqlx::query_as::<_, DraftRow>("SELECT * FROM drafts ORDER BY rowid DESC LIMIT ?1")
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
        let mut tx = pool.begin().await?;
        let result = sqlx::query(
            "UPDATE drafts SET subject = COALESCE(?1, subject), body = ?2, status = ?3 WHERE id = ?4",
        )
        .bind(subject)
        .bind(body)
        .bind(status.as_str())
        .bind(id)
        .execute(&mut *tx)
        .await?;

        if result.rows_affected() == 0 {
            return Err(StoreError::NotFound(format!("Draft {} not found", id)));
        }
        sqlx::query("DELETE FROM monitor_state WHERE key IN (?,?)")
            .bind(format!("notified:d:{id}:true"))
            .bind(format!("notified:d:{id}:false"))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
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

#[cfg(test)]
mod notification_queue_tests {
    use super::*;
    use crate::{
        repos::{ContactRepo, LearningRepo, OpportunityRepo},
        Database,
    };
    use get_hired_core::types::{Contact, Opportunity, SourceKind};
    #[tokio::test]
    async fn undelivered_cards_after_one_hundred_delivered_drafts_are_not_starved_and_edits_requeue(
    ) {
        let db = Database::in_memory().await.unwrap();
        let opp = Opportunity::new("Engineer", "Queue", SourceKind::Manual);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
        let contact = Contact::new("Founder");
        ContactRepo::upsert(db.pool(), &contact).await.unwrap();
        let mut last_id = String::new();
        let mut first_id = String::new();
        for n in 0..101 {
            let draft = Draft {
                id: Id::new(),
                opportunity_id: opp.id,
                contact_id: contact.id,
                channel: MessageChannel::Email,
                subject: None,
                body: format!("Draft {n}"),
                evidence_refs: vec![],
                hook: None,
                status: DraftStatus::PendingApproval,
                created_at: Utc::now(),
            };
            DraftRepo::insert(db.pool(), &draft).await.unwrap();
            if n == 0 {
                first_id = draft.id.to_string();
            }
            if n < 100 {
                for mode in [true, false] {
                    LearningRepo::set_state(
                        db.pool(),
                        &format!("notified:d:{}:{mode}", draft.id),
                        "delivered",
                    )
                    .await
                    .unwrap();
                }
            } else {
                last_id = draft.id.to_string();
            }
        }
        let queue = DraftRepo::unnotified(db.pool(), DraftStatus::PendingApproval, false, 100)
            .await
            .unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].id.to_string(), last_id);
        DraftRepo::update_body_and_status(
            db.pool(),
            &first_id,
            None,
            "Edited",
            DraftStatus::Edited,
        )
        .await
        .unwrap();
        for mode in [true, false] {
            let queue = DraftRepo::unnotified(db.pool(), DraftStatus::Edited, mode, 1)
                .await
                .unwrap();
            assert_eq!(queue.len(), 1);
            assert_eq!(queue[0].id.to_string(), first_id);
        }
    }
}
