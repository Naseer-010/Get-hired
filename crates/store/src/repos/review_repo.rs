//! Read models for the review queue. Only history is limited, never open work.
use crate::models::{ApplicationRow, DraftRow};
use crate::StoreError;
use sqlx::{FromRow, Pool, Sqlite};

#[derive(FromRow)]
pub struct ReviewCounts {
    pub drafts: i64,
    pub sent: i64,
    pub replies: i64,
    pub scheduled: i64,
    pub applications: i64,
    pub pending: i64,
    pub filling: i64,
    pub failed: i64,
    pub submitted: i64,
}

#[derive(FromRow)]
pub struct DraftReview {
    #[sqlx(flatten)]
    pub draft: DraftRow,
    pub company: String,
    pub title: String,
    pub name: String,
    pub destination: Option<String>,
    pub reply: Option<String>,
    pub next_followup: Option<String>,
}

#[derive(FromRow)]
pub struct ApplicationReview {
    #[sqlx(flatten)]
    pub application: ApplicationRow,
    pub company: String,
    pub title: String,
    pub url: Option<String>,
}

pub struct ReviewRepo;

impl ReviewRepo {
    pub async fn counts(pool: &Pool<Sqlite>) -> Result<ReviewCounts, StoreError> {
        Ok(sqlx::query_as(
            "SELECT
             (SELECT count(*) FROM drafts WHERE status IN ('pending_approval','edited','generated')) AS drafts,
             (SELECT count(*) FROM sent_messages) AS sent,
             (SELECT count(*) FROM sent_messages WHERE reply_detected) AS replies,
             (SELECT count(*) FROM followups WHERE status='scheduled') AS scheduled,
             count(*) AS applications,
             count(*) FILTER (WHERE status='pending_approval') AS pending,
             count(*) FILTER (WHERE status='filling') AS filling,
             count(*) FILTER (WHERE status='failed') AS failed,
             count(*) FILTER (WHERE status='submitted') AS submitted
             FROM applications",
        ).fetch_one(pool).await?)
    }

    pub async fn drafts(pool: &Pool<Sqlite>, history: i64) -> Result<Vec<DraftReview>, StoreError> {
        Ok(sqlx::query_as(
            "WITH queue AS (
                SELECT rowid AS seq, *, status IN ('pending_approval','edited','generated') AS open
                FROM drafts
             )
             SELECT d.*, o.title, o.company, c.name,
                    CASE d.channel WHEN 'email' THEN c.email WHEN 'linkedin' THEN c.linkedin
                                   WHEN 'twitter' THEN c.twitter END AS destination,
                    m.reply, f.next_followup
             FROM queue d JOIN opportunities o ON o.id=d.opportunity_id
             JOIN contacts c ON c.id=d.contact_id
             LEFT JOIN (SELECT draft_id, max(coalesce(reply_snippet,'Reply received')) AS reply
                        FROM sent_messages WHERE reply_detected GROUP BY draft_id) m ON m.draft_id=d.id
             LEFT JOIN (SELECT draft_id, min(scheduled_at) AS next_followup
                        FROM followups WHERE status='scheduled' GROUP BY draft_id) f ON f.draft_id=d.id
             WHERE d.open OR d.seq IN (SELECT seq FROM queue WHERE NOT open ORDER BY seq DESC LIMIT ?)
             ORDER BY d.open DESC, d.seq DESC",
        ).bind(history).fetch_all(pool).await?)
    }

    pub async fn applications(
        pool: &Pool<Sqlite>,
        history: i64,
    ) -> Result<Vec<ApplicationReview>, StoreError> {
        Ok(sqlx::query_as(
            "WITH queue AS (
                SELECT rowid AS seq, *, status IN ('pending_approval','filling','failed') AS open
                FROM applications
             )
             SELECT a.*, o.title, o.company, o.url
             FROM queue a JOIN opportunities o ON o.id=a.opportunity_id
             WHERE a.open OR a.seq IN (SELECT seq FROM queue WHERE NOT open ORDER BY seq DESC LIMIT ?)
             ORDER BY a.open DESC, (a.status='pending_approval') DESC, a.seq DESC",
        ).bind(history).fetch_all(pool).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::{ContactRepo, OpportunityRepo};
    use crate::Database;
    use get_hired_core::types::{Contact, Opportunity, SourceKind};

    #[tokio::test]
    async fn older_reviews_survive_history_limit_and_keep_their_context() {
        let db = Database::in_memory().await.unwrap();
        let pool = db.pool();
        let role = Opportunity::new("Engineer", "Acme", SourceKind::Manual);
        OpportunityRepo::insert(pool, &role).await.unwrap();
        let mut contact = Contact::new("Ada");
        contact.email = Some("ada@example.org".into());
        ContactRepo::upsert(pool, &contact).await.unwrap();
        for (id, draft, app) in [
            ("1", "edited", "filling"),
            ("2", "pending_approval", "pending_approval"),
            ("3", "sent", "submitted"),
            ("4", "skipped", "skipped"),
        ] {
            sqlx::query("INSERT INTO drafts(id, opportunity_id, contact_id, channel, body, status) VALUES(?,?,?,'email','Hello',?)")
                .bind(id).bind(role.id.to_string()).bind(contact.id.to_string()).bind(draft).execute(pool).await.unwrap();
            sqlx::query("INSERT INTO applications(id, opportunity_id, platform, status) VALUES(?,?,'lever',?)")
                .bind(id).bind(role.id.to_string()).bind(app).execute(pool).await.unwrap();
        }
        let drafts = ReviewRepo::drafts(pool, 1).await.unwrap();
        assert_eq!(
            drafts
                .iter()
                .map(|r| r.draft.id.as_str())
                .collect::<Vec<_>>(),
            ["2", "1", "4"]
        );
        assert_eq!(drafts[1].destination.as_deref(), Some("ada@example.org"));
        let apps = ReviewRepo::applications(pool, 1).await.unwrap();
        assert_eq!(
            apps.iter()
                .map(|r| r.application.id.as_str())
                .collect::<Vec<_>>(),
            ["2", "1", "4"]
        );
        assert_eq!(apps[1].company, "Acme");
        let counts = ReviewRepo::counts(pool).await.unwrap();
        assert_eq!(
            (
                counts.drafts,
                counts.pending,
                counts.filling,
                counts.applications,
                counts.submitted
            ),
            (2, 1, 1, 4, 1)
        );
    }
}
