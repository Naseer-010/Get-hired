use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::DailyStatsRow;

pub struct DailyStatsRepo;

impl DailyStatsRepo {
    /// Increment a daily metric counter for today (UTC date).
    pub async fn increment_today(
        pool: &Pool<Sqlite>,
        metric: &str,
        delta: i64,
    ) -> Result<i64, StoreError> {
        sqlx::query(
            r#"INSERT INTO daily_stats (date, metric, value)
            VALUES (date('now'), ?1, ?2)
            ON CONFLICT(date, metric) DO UPDATE SET value = value + ?2"#,
        )
        .bind(metric)
        .bind(delta)
        .execute(pool)
        .await?;

        Self::get_today(pool, metric).await
    }

    /// Get today's value for a metric.
    pub async fn get_today(pool: &Pool<Sqlite>, metric: &str) -> Result<i64, StoreError> {
        let row = sqlx::query_as::<_, DailyStatsRow>(
            "SELECT * FROM daily_stats WHERE date = date('now') AND metric = ?1",
        )
        .bind(metric)
        .fetch_optional(pool)
        .await?;

        Ok(row.map(|r| r.value).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    #[tokio::test]
    async fn test_daily_stats_increment() {
        let db = Database::in_memory().await.unwrap();
        assert_eq!(
            DailyStatsRepo::get_today(db.pool(), "emails_sent")
                .await
                .unwrap(),
            0
        );
        let v1 = DailyStatsRepo::increment_today(db.pool(), "emails_sent", 1)
            .await
            .unwrap();
        let v2 = DailyStatsRepo::increment_today(db.pool(), "emails_sent", 2)
            .await
            .unwrap();
        assert_eq!(v1, 1);
        assert_eq!(v2, 3);
        db.close().await;
    }
}
