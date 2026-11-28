use chrono::{DateTime, Utc};
use sqlx::{Pool, Sqlite};
use tracing::instrument;

use crate::error::StoreError;
use crate::models::OpportunityRow;
use get_hired_core::types::{Id, Opportunity, OpportunityStage, SourceKind};

pub struct OpportunityRepo;

impl OpportunityRepo {
    /// Insert a new opportunity, deduplicating by source + source_id.
    ///
    /// Returns `true` if a new row was inserted, `false` if skipped as duplicate.
    #[instrument(skip(pool, opp), fields(company = %opp.company, source = %opp.source))]
    pub async fn insert(pool: &Pool<Sqlite>, opp: &Opportunity) -> Result<bool, StoreError> {
        let source = opp.source.as_str();
        let stage = opp.stage.as_str();
        let score_reasons = serde_json::to_string(&opp.score_reasons).ok();
        let tags = serde_json::to_string(&opp.tags).ok();
        let raw_data = opp.raw_data.as_ref().map(|d| d.to_string());

        let result = sqlx::query(
            r#"INSERT OR IGNORE INTO opportunities
            (id, title, company, url, description, location, remote, source, source_id,
             stage, score, score_reasons, tags, raw_data, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"#,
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
        .bind(stage)
        .bind(opp.score)
        .bind(&score_reasons)
        .bind(&tags)
        .bind(&raw_data)
        .bind(opp.created_at.to_rfc3339())
        .bind(opp.updated_at.to_rfc3339())
        .execute(pool)
        .await?;

        Ok(result.rows_affected() > 0)
    }

    /// Get opportunities by stage.
    pub async fn by_stage(
        pool: &Pool<Sqlite>,
        stage: OpportunityStage,
    ) -> Result<Vec<OpportunityRow>, StoreError> {
        Self::by_stage_limit(pool, stage, 500).await
    }

    /// Get up to `limit` opportunities in a given stage.
    pub async fn by_stage_limit(
        pool: &Pool<Sqlite>,
        stage: OpportunityStage,
        limit: i64,
    ) -> Result<Vec<OpportunityRow>, StoreError> {
        let rows = sqlx::query_as::<_, OpportunityRow>(
            "SELECT * FROM opportunities WHERE stage = ?1 ORDER BY score DESC NULLS LAST, rowid ASC LIMIT ?2",
        )
        .bind(stage.as_str())
        .bind(limit)
        .fetch_all(pool)
        .await?;

        Ok(rows)
    }

    /// Get top scored/researched opportunities eligible for daily digest.
    pub async fn top_for_digest(
        pool: &Pool<Sqlite>,
        min_score: f64,
        limit: i64,
    ) -> Result<Vec<OpportunityRow>, StoreError> {
        let rows = sqlx::query_as::<_, OpportunityRow>(
            r#"SELECT * FROM opportunities
            WHERE stage IN ('researched', 'scored')
              AND score IS NOT NULL
              AND score >= ?1
            ORDER BY score DESC, updated_at DESC
            LIMIT ?2"#,
        )
        .bind(min_score)
        .bind(limit)
        .fetch_all(pool)
        .await?;

        Ok(rows)
    }

    /// Update the stage of an opportunity.
    pub async fn update_stage(
        pool: &Pool<Sqlite>,
        id: &str,
        stage: OpportunityStage,
    ) -> Result<(), StoreError> {
        let result = sqlx::query(
            "UPDATE opportunities SET stage = ?1, updated_at = datetime('now') WHERE id = ?2",
        )
        .bind(stage.as_str())
        .bind(id)
        .execute(pool)
        .await?;

        if result.rows_affected() == 0 {
            return Err(StoreError::NotFound(format!("Opportunity {} not found", id)));
        }
        Ok(())
    }

    /// Update the score for an opportunity and transition to `'scored'`.
    pub async fn update_score(
        pool: &Pool<Sqlite>,
        id: &str,
        score: f64,
        reasons: &[String],
    ) -> Result<(), StoreError> {
        Self::update_score_and_stage(pool, id, score, reasons, OpportunityStage::Scored).await
    }

    /// Update the score, reasons, and stage atomically.
    pub async fn update_score_and_stage(
        pool: &Pool<Sqlite>,
        id: &str,
        score: f64,
        reasons: &[String],
        stage: OpportunityStage,
    ) -> Result<(), StoreError> {
        let reasons_json = serde_json::to_string(reasons)?;
        let result = sqlx::query(
            "UPDATE opportunities SET score = ?1, score_reasons = ?2, stage = ?3, updated_at = datetime('now') WHERE id = ?4",
        )
        .bind(score)
        .bind(&reasons_json)
        .bind(stage.as_str())
        .bind(id)
        .execute(pool)
        .await?;

        if result.rows_affected() == 0 {
            return Err(StoreError::NotFound(format!("Opportunity {} not found", id)));
        }
        Ok(())
    }

    /// Check if an opportunity from this source already exists.
    pub async fn exists_by_source(
        pool: &Pool<Sqlite>,
        source: &str,
        source_id: &str,
    ) -> Result<bool, StoreError> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM opportunities WHERE source = ?1 AND source_id = ?2",
        )
        .bind(source)
        .bind(source_id)
        .fetch_one(pool)
        .await?;

        Ok(count > 0)
    }

    /// Check cross-source duplication by normalized company + title.
    pub async fn exists_by_company_and_title(
        pool: &Pool<Sqlite>,
        company: &str,
        title: &str,
    ) -> Result<bool, StoreError> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM opportunities WHERE lower(trim(company)) = lower(trim(?1)) AND lower(trim(title)) = lower(trim(?2))",
        )
        .bind(company)
        .bind(title)
        .fetch_one(pool)
        .await?;

        Ok(count > 0)
    }

    /// Get a single opportunity by ID.
    pub async fn get_by_id(pool: &Pool<Sqlite>, id: &str) -> Result<OpportunityRow, StoreError> {
        sqlx::query_as::<_, OpportunityRow>("SELECT * FROM opportunities WHERE id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| StoreError::NotFound(format!("Opportunity {} not found", id)))
    }

    /// Get recent opportunities (highest scored or newest).
    pub async fn recent(
        pool: &Pool<Sqlite>,
        limit: i64,
    ) -> Result<Vec<OpportunityRow>, StoreError> {
        let rows = sqlx::query_as::<_, OpportunityRow>(
            "SELECT * FROM opportunities ORDER BY created_at DESC LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(pool)
        .await?;

        Ok(rows)
    }

    /// Count total opportunities.
    pub async fn count_total(pool: &Pool<Sqlite>) -> Result<i64, StoreError> {
        let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM opportunities")
            .fetch_one(pool)
            .await?;
        Ok(count)
    }

    /// Count opportunities grouped by stage.
    pub async fn count_by_stage(pool: &Pool<Sqlite>) -> Result<Vec<(String, i64)>, StoreError> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT stage, COUNT(*) as cnt FROM opportunities GROUP BY stage ORDER BY cnt DESC",
        )
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Convert an [`OpportunityRow`] back into a domain [`Opportunity`].
    pub fn row_to_domain(row: &OpportunityRow) -> Result<Opportunity, StoreError> {
        let id = uuid::Uuid::parse_str(&row.id)
            .map(Id)
            .unwrap_or_else(|_| Id::new());
        let source = parse_source_kind(&row.source);
        let stage = parse_stage(&row.stage);
        let score_reasons: Vec<String> = row
            .score_reasons
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        let tags: Vec<String> = row
            .tags
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        let raw_data: Option<serde_json::Value> = row
            .raw_data
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?;
        let created_at = DateTime::parse_from_rfc3339(&row.created_at)
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let updated_at = DateTime::parse_from_rfc3339(&row.updated_at)
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());

        Ok(Opportunity {
            id,
            title: row.title.clone(),
            company: row.company.clone(),
            url: row.url.clone(),
            description: row.description.clone(),
            location: row.location.clone(),
            remote: row.remote,
            source,
            source_id: row.source_id.clone(),
            stage,
            score: row.score,
            score_reasons,
            contacts: vec![],
            tags,
            raw_data,
            created_at,
            updated_at,
        })
    }
}

fn parse_source_kind(s: &str) -> SourceKind {
    match s.trim_matches('"') {
        "yc_directory" => SourceKind::YcDirectory,
        "hacker_news" => SourceKind::HackerNews,
        "greenhouse" => SourceKind::Greenhouse,
        "lever" => SourceKind::Lever,
        "ashby" => SourceKind::Ashby,
        "workable" => SourceKind::Workable,
        "funding_news" => SourceKind::FundingNews,
        "product_hunt" => SourceKind::ProductHunt,
        "github" => SourceKind::GitHub,
        "manual" => SourceKind::Manual,
        other => SourceKind::Custom(other.strip_prefix("custom:").unwrap_or(other).to_string()),
    }
}

fn parse_stage(s: &str) -> OpportunityStage {
    match s.trim_matches('"') {
        "discovered" => OpportunityStage::Discovered,
        "deduped" => OpportunityStage::Deduped,
        "scored" => OpportunityStage::Scored,
        "researched" => OpportunityStage::Researched,
        "drafted" => OpportunityStage::Drafted,
        "pending_approval" => OpportunityStage::PendingApproval,
        "approved" => OpportunityStage::Approved,
        "acted" => OpportunityStage::Acted,
        "tracking" => OpportunityStage::Tracking,
        "follow_up" => OpportunityStage::FollowUp,
        "completed" => OpportunityStage::Completed,
        "skipped" => OpportunityStage::Skipped,
        "failed" => OpportunityStage::Failed,
        _ => OpportunityStage::Discovered,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    #[tokio::test]
    async fn test_opportunity_crud_and_dedupe() {
        let db = Database::in_memory().await.unwrap();

        let mut opp1 = Opportunity::new("Rust Engineer", "Acme AI", SourceKind::YcDirectory);
        opp1.source_id = Some("yc-acme-1".to_string());
        let id = opp1.id.to_string();

        assert!(OpportunityRepo::insert(db.pool(), &opp1).await.unwrap());

        // Duplicate source + source_id should be ignored
        let mut opp_dup = Opportunity::new("Rust Engineer", "Acme AI", SourceKind::YcDirectory);
        opp_dup.source_id = Some("yc-acme-1".to_string());
        assert!(!OpportunityRepo::insert(db.pool(), &opp_dup).await.unwrap());

        assert!(
            OpportunityRepo::exists_by_company_and_title(db.pool(), "acme ai", "Rust Engineer")
                .await
                .unwrap()
        );

        let discovered = OpportunityRepo::by_stage(db.pool(), OpportunityStage::Discovered)
            .await
            .unwrap();
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].stage, "discovered");

        OpportunityRepo::update_score(db.pool(), &id, 0.92, &["Rust fit".to_string()])
            .await
            .unwrap();
        let loaded = OpportunityRepo::get_by_id(db.pool(), &id).await.unwrap();
        assert_eq!(loaded.score, Some(0.92));
        assert_eq!(loaded.stage, "scored");

        let digest_items = OpportunityRepo::top_for_digest(db.pool(), 0.7, 10)
            .await
            .unwrap();
        assert_eq!(digest_items.len(), 1);

        let domain = OpportunityRepo::row_to_domain(&loaded).unwrap();
        assert_eq!(domain.company, "Acme AI");
        assert_eq!(domain.stage, OpportunityStage::Scored);

        OpportunityRepo::update_stage(db.pool(), &id, OpportunityStage::Approved)
            .await
            .unwrap();
        let counts = OpportunityRepo::count_by_stage(db.pool()).await.unwrap();
        assert_eq!(counts, vec![("approved".to_string(), 1)]);

        db.close().await;
    }
}
