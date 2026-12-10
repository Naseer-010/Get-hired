//! Durable outbound intent and receipts: unknown network outcomes require reconciliation.
use crate::error::StoreError;
use serde::Serialize;
use sqlx::{Pool, Sqlite};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ActionRecord {
    pub id: String,
    pub recipient_key: Option<String>,
    pub payload: String,
    pub receipt: Option<String>,
    pub created_at: String,
}

pub struct ActionRepo;
impl ActionRepo {
    pub async fn get(pool: &Pool<Sqlite>, id: &str) -> Result<Option<ActionRecord>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id,recipient_key,payload,receipt,created_at FROM outbound_actions WHERE id=?",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?)
    }
    /// A unique cold-contact recipient also prevents two processes sending different drafts.
    pub async fn claim(
        pool: &Pool<Sqlite>,
        id: &str,
        recipient: Option<&str>,
        payload: &str,
    ) -> Result<bool, StoreError> {
        Ok(sqlx::query(
            "INSERT OR IGNORE INTO outbound_actions(id,recipient_key,payload) VALUES(?,?,?)",
        )
        .bind(id)
        .bind(recipient)
        .bind(payload)
        .execute(pool)
        .await?
        .rows_affected()
            == 1)
    }
    /// Reserve against the daily cap in the same SQLite write as claiming the action.
    pub async fn claim_capped(
        pool: &Pool<Sqlite>,
        id: &str,
        recipient: Option<&str>,
        payload: &str,
        cap: u32,
        application: bool,
    ) -> Result<bool, StoreError> {
        let pattern = if application { "app:%" } else { "%" };
        let exclude = if application { "" } else { "app:%" };
        let metric = if application {
            "applications_submitted"
        } else {
            "emails_sent"
        };
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        // Snapshot pre-journal activity once per UTC day so upgrades respect existing caps.
        let key: String =
            sqlx::query_scalar("SELECT 'reservation_base:' || ? || ':' || date('now')")
                .bind(metric)
                .fetch_one(&mut *tx)
                .await?;
        sqlx::query("INSERT OR IGNORE INTO monitor_state(key,value) SELECT ?, CAST(COALESCE((SELECT value FROM daily_stats WHERE date=date('now') AND metric=?),0) AS TEXT)").bind(&key).bind(metric).execute(&mut *tx).await?;
        let claimed = sqlx::query("INSERT OR IGNORE INTO outbound_actions(id,recipient_key,payload) SELECT ?,?,? WHERE (SELECT count(*) FROM outbound_actions WHERE date(created_at)=date('now') AND id LIKE ? AND id NOT LIKE ?) + CAST((SELECT value FROM monitor_state WHERE key=?) AS INTEGER) < ?")
            .bind(id).bind(recipient).bind(payload).bind(pattern).bind(exclude).bind(&key).bind(cap).execute(&mut *tx).await?.rows_affected() == 1;
        tx.commit().await?;
        Ok(claimed)
    }

    pub async fn receipt(pool: &Pool<Sqlite>, id: &str, receipt: &str) -> Result<(), StoreError> {
        sqlx::query("UPDATE outbound_actions SET receipt=?,updated_at=datetime('now') WHERE id=?")
            .bind(receipt)
            .bind(id)
            .execute(pool)
            .await?;
        Ok(())
    }
    pub async fn pending(pool: &Pool<Sqlite>) -> Result<Vec<ActionRecord>, StoreError> {
        Ok(sqlx::query_as("SELECT id,recipient_key,payload,receipt,created_at FROM outbound_actions WHERE receipt IS NULL ORDER BY created_at").fetch_all(pool).await?)
    }
    /// Operator explicitly establishes no delivery occurred before clearing an unknown intent.
    pub async fn retry(pool: &Pool<Sqlite>, id: &str) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM outbound_actions WHERE id=? AND receipt IS NULL")
            .bind(id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn daily_reservations_include_existing_stats_and_separate_channels() {
        let db = crate::Database::in_memory().await.unwrap();
        crate::repos::DailyStatsRepo::increment_today(db.pool(), "emails_sent", 1)
            .await
            .unwrap();
        assert!(ActionRepo::claim_capped(
            db.pool(),
            "email1",
            Some("one@example.com"),
            "body",
            2,
            false
        )
        .await
        .unwrap());
        assert!(!ActionRepo::claim_capped(
            db.pool(),
            "email2",
            Some("two@example.com"),
            "body",
            2,
            false
        )
        .await
        .unwrap());
        assert!(
            ActionRepo::claim_capped(db.pool(), "app:one", None, "form", 1, true)
                .await
                .unwrap()
        );
        assert!(
            !ActionRepo::claim_capped(db.pool(), "app:two", None, "form", 1, true)
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn intent_survives_retries_and_prevents_duplicate_recipient() {
        let db = crate::Database::in_memory().await.unwrap();
        assert!(
            ActionRepo::claim(db.pool(), "draft1", Some("a@example.com"), "body")
                .await
                .unwrap()
        );
        assert!(
            !ActionRepo::claim(db.pool(), "draft1", Some("a@example.com"), "body")
                .await
                .unwrap()
        );
        assert!(
            !ActionRepo::claim(db.pool(), "draft2", Some("a@example.com"), "body2")
                .await
                .unwrap()
        );
        assert_eq!(ActionRepo::pending(db.pool()).await.unwrap().len(), 1);
        ActionRepo::receipt(db.pool(), "draft1", "receipt")
            .await
            .unwrap();
        ActionRepo::retry(db.pool(), "draft1").await.unwrap();
        assert_eq!(
            ActionRepo::get(db.pool(), "draft1")
                .await
                .unwrap()
                .unwrap()
                .receipt
                .as_deref(),
            Some("receipt")
        );
    }
}
