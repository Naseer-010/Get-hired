use serde_json::Value;
use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::AuditLogRow;

pub struct AuditRepo;

impl AuditRepo {
    /// Append an event to the audit log.
    pub async fn log(
        pool: &Pool<Sqlite>,
        event_kind: &str,
        opportunity_id: Option<&str>,
        data: Option<&Value>,
    ) -> Result<(), StoreError> {
        let data_str = data.map(|d| d.to_string());
        sqlx::query("INSERT INTO audit_log (event_kind, opportunity_id, data) VALUES (?1, ?2, ?3)")
            .bind(event_kind)
            .bind(opportunity_id)
            .bind(&data_str)
            .execute(pool)
            .await?;
        Ok(())
    }

    /// Get recent audit log entries.
    pub async fn recent(pool: &Pool<Sqlite>, limit: i64) -> Result<Vec<AuditLogRow>, StoreError> {
        let rows =
            sqlx::query_as::<_, AuditLogRow>("SELECT * FROM audit_log ORDER BY id DESC LIMIT ?1")
                .bind(limit)
                .fetch_all(pool)
                .await?;
        Ok(rows)
    }

    /// Get audit log entries by event kind.
    pub async fn by_kind(pool: &Pool<Sqlite>, kind: &str) -> Result<Vec<AuditLogRow>, StoreError> {
        let rows = sqlx::query_as::<_, AuditLogRow>(
            "SELECT * FROM audit_log WHERE event_kind = ?1 ORDER BY id DESC",
        )
        .bind(kind)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Count events today for rate limiting.
    pub async fn count_today(pool: &Pool<Sqlite>, event_kind: &str) -> Result<i64, StoreError> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM audit_log WHERE event_kind = ?1 AND date(created_at) = date('now')",
        )
        .bind(event_kind)
        .fetch_one(pool)
        .await?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    #[tokio::test]
    async fn test_audit_log_append_and_query() {
        let db = Database::in_memory().await.unwrap();
        let payload = serde_json::json!({"name": "Ada"});
        AuditRepo::log(db.pool(), "profile_ingested", None, Some(&payload))
            .await
            .unwrap();
        AuditRepo::log(db.pool(), "email_sent", Some("opp-1"), None)
            .await
            .unwrap();

        let recent = AuditRepo::recent(db.pool(), 10).await.unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].event_kind, "email_sent");

        assert_eq!(
            AuditRepo::count_today(db.pool(), "email_sent")
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            AuditRepo::by_kind(db.pool(), "profile_ingested")
                .await
                .unwrap()
                .len(),
            1
        );

        db.close().await;
    }
}
