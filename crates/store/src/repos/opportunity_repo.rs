use sqlx::{Pool, Sqlite};
use tracing::instrument;

use crate::error::StoreError;
use crate::models::OpportunityRow;
use get_hired_core::types::{Opportunity, OpportunityStage};

pub struct OpportunityRepo;

impl OpportunityRepo {
    /// Insert a new opportunity, deduplicating by source + source_id
    #[instrument(skip(pool, opp), fields(company = %opp.company, source = %opp.source))]
    pub async fn insert(pool: &Pool<Sqlite>, opp: &Opportunity) -> Result<(), StoreError> {
        let source = serde_json::to_string(&opp.source).unwrap_or_default();
        let stage = serde_json::to_string(&opp.stage).unwrap_or_default();
        let score_reasons = serde_json::to_string(&opp.score_reasons).ok();
        let tags = serde_json::to_string(&opp.tags).ok();
        let raw_data = opp.raw_data.as_ref().map(|d| d.to_string());

        sqlx::query(
            r#"INSERT OR IGNORE INTO opportunities
            (id, title, company, url, description, location, remote, source, source_id,
             stage, score, score_reasons, tags, raw_data, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"#
        )
        .bind(opp.id.to_string())
        .bind(&opp.title)
        .bind(&opp.company)
        .bind(&opp.url)
        .bind(&opp.description)
        .bind(&opp.location)
        .bind(opp.remote)
        .bind(&source)
        .bind(&opp.source_id)
        .bind(&stage)
        .bind(opp.score)
        .bind(&score_reasons)
        .bind(&tags)
        .bind(&raw_data)
        .bind(opp.created_at.to_rfc3339())
        .bind(opp.updated_at.to_rfc3339())
        .execute(pool)
        .await?;

        Ok(())
    }

    /// Get opportunities by stage
    pub async fn by_stage(
        pool: &Pool<Sqlite>,
        stage: OpportunityStage,
    ) -> Result<Vec<OpportunityRow>, StoreError> {
        let stage_str = serde_json::to_string(&stage).unwrap_or_default();
        let rows = sqlx::query_as::<_, OpportunityRow>(
            "SELECT * FROM opportunities WHERE stage = ?1 ORDER BY created_at DESC"
        )
        .bind(&stage_str)
        .fetch_all(pool)
        .await?;

        Ok(rows)
    }

    /// Update the stage of an opportunity
    pub async fn update_stage(
        pool: &Pool<Sqlite>,
        id: &str,
        stage: OpportunityStage,
    ) -> Result<(), StoreError> {
        let stage_str = serde_json::to_string(&stage).unwrap_or_default();
        let result = sqlx::query(
            "UPDATE opportunities SET stage = ?1, updated_at = datetime('now') WHERE id = ?2"
        )
        .bind(&stage_str)
        .bind(id)
        .execute(pool)
        .await?;

        if result.rows_affected() == 0 {
            return Err(StoreError::NotFound(format!("Opportunity {} not found", id)));
        }
        Ok(())
    }

    /// Update the score for an opportunity
    pub async fn update_score(
        pool: &Pool<Sqlite>,
        id: &str,
        score: f64,
        reasons: &[String],
    ) -> Result<(), StoreError> {
        let reasons_json = serde_json::to_string(reasons)?;
        sqlx::query(
            "UPDATE opportunities SET score = ?1, score_reasons = ?2, updated_at = datetime('now') WHERE id = ?3"
        )
        .bind(score)
        .bind(&reasons_json)
        .bind(id)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Check if an opportunity from this source already exists
    pub async fn exists_by_source(
        pool: &Pool<Sqlite>,
        source: &str,
        source_id: &str,
    ) -> Result<bool, StoreError> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM opportunities WHERE source = ?1 AND source_id = ?2"
        )
        .bind(source)
        .bind(source_id)
        .fetch_one(pool)
        .await?;

        Ok(count > 0)
    }

    /// Get a single opportunity by ID
    pub async fn get_by_id(
        pool: &Pool<Sqlite>,
        id: &str,
    ) -> Result<OpportunityRow, StoreError> {
        sqlx::query_as::<_, OpportunityRow>(
            "SELECT * FROM opportunities WHERE id = ?1"
        )
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| StoreError::NotFound(format!("Opportunity {} not found", id)))
    }

    /// Get recent opportunities
    pub async fn recent(
        pool: &Pool<Sqlite>,
        limit: i64,
    ) -> Result<Vec<OpportunityRow>, StoreError> {
        let rows = sqlx::query_as::<_, OpportunityRow>(
            "SELECT * FROM opportunities ORDER BY created_at DESC LIMIT ?1"
        )
        .bind(limit)
        .fetch_all(pool)
        .await?;

        Ok(rows)
    }
}
