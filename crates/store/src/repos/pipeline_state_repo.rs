use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::PipelineStateRow;

pub struct PipelineStateRepo;

impl PipelineStateRepo {
    /// Record or update durable pipeline state for crash-resume and retry backoff.
    pub async fn upsert(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
        current_stage: &str,
        retry_count: i32,
        last_error: Option<&str>,
        next_retry_at: Option<&str>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            r#"INSERT OR REPLACE INTO pipeline_state
            (opportunity_id, current_stage, retry_count, last_error, next_retry_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))"#,
        )
        .bind(opportunity_id)
        .bind(current_stage)
        .bind(retry_count)
        .bind(last_error)
        .bind(next_retry_at)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Get pipeline state for a single opportunity.
    pub async fn get(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
    ) -> Result<Option<PipelineStateRow>, StoreError> {
        let row = sqlx::query_as::<_, PipelineStateRow>(
            "SELECT * FROM pipeline_state WHERE opportunity_id = ?1",
        )
        .bind(opportunity_id)
        .fetch_optional(pool)
        .await?;
        Ok(row)
    }

    /// Return items eligible for retry (having an error, under `max_retries`, and `next_retry_at <= now`).
    pub async fn due_retries(
        pool: &Pool<Sqlite>,
        max_retries: i32,
    ) -> Result<Vec<PipelineStateRow>, StoreError> {
        let rows = sqlx::query_as::<_, PipelineStateRow>(
            r#"SELECT * FROM pipeline_state
            WHERE last_error IS NOT NULL
              AND retry_count < ?1
              AND (next_retry_at IS NULL OR next_retry_at <= datetime('now'))
            ORDER BY updated_at ASC"#,
        )
        .bind(max_retries)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Clear error state once a stage succeeds.
    pub async fn mark_clean(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
        stage: &str,
    ) -> Result<(), StoreError> {
        Self::upsert(pool, opportunity_id, stage, 0, None, None).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::OpportunityRepo;
    use crate::Database;
    use get_hired_core::types::{Opportunity, SourceKind};

    #[tokio::test]
    async fn test_pipeline_state_retry_tracking() {
        let db = Database::in_memory().await.unwrap();
        let opp = Opportunity::new("Rust Eng", "TestCo", SourceKind::Greenhouse);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
        let id = opp.id.to_string();

        PipelineStateRepo::upsert(
            db.pool(),
            &id,
            "discovered",
            1,
            Some("timeout"),
            Some("2020-01-01T00:00:00Z"),
        )
        .await
        .unwrap();

        let due = PipelineStateRepo::due_retries(db.pool(), 3).await.unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].retry_count, 1);

        PipelineStateRepo::mark_clean(db.pool(), &id, "scored")
            .await
            .unwrap();
        let due_after = PipelineStateRepo::due_retries(db.pool(), 3).await.unwrap();
        assert!(due_after.is_empty());

        db.close().await;
    }
}
