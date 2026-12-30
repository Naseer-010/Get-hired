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

    /// Independent work queues: outreach progress never hides an eligible ATS form.
    pub async fn workflow_candidates(
        pool: &Pool<Sqlite>,
        threshold: f64,
        limit: i64,
        outreach: bool,
    ) -> Result<Vec<OpportunityRow>, StoreError> {
        let query = if outreach {
            "SELECT o.* FROM opportunities o WHERE o.score>=? AND o.stage NOT IN ('skipped','failed') AND EXISTS(SELECT 1 FROM dossiers d WHERE d.opportunity_id=o.id) AND NOT EXISTS(SELECT 1 FROM drafts d WHERE d.opportunity_id=o.id) AND NOT EXISTS(SELECT 1 FROM pipeline_state p WHERE p.opportunity_id=o.id AND p.next_retry_at IS NOT NULL AND datetime(p.next_retry_at)>datetime('now')) AND EXISTS(SELECT 1 FROM opportunity_contacts oc JOIN contacts c ON c.id=oc.contact_id WHERE oc.opportunity_id=o.id AND ((trim(coalesce(c.email,''))<>'' AND NOT EXISTS(SELECT 1 FROM sent_messages sm WHERE sm.contact_id=c.id OR lower(trim(sm.recipient_email))=lower(trim(c.email)))) OR trim(coalesce(c.linkedin,''))<>'' OR trim(coalesce(c.twitter,''))<>'')) ORDER BY o.score DESC,o.rowid ASC LIMIT ?"
        } else {
            // Inspect the authority, not an arbitrary URL substring, before applying LIMIT.
            // Thus unsupported sites and lookalike domains cannot monopolize this queue.
            "WITH ats AS (SELECT o.*,lower(substr(o.url,9,instr(substr(o.url,9)||'/', '/')-1)) AS authority FROM opportunities o WHERE lower(substr(o.url,1,8))='https://') SELECT o.* FROM ats o WHERE o.score>=? AND o.stage NOT IN ('skipped','failed') AND NOT EXISTS(SELECT 1 FROM applications a WHERE a.opportunity_id=o.id) AND NOT EXISTS(SELECT 1 FROM pipeline_state p WHERE p.opportunity_id=o.id AND p.next_retry_at IS NOT NULL AND datetime(p.next_retry_at)>datetime('now')) AND (o.authority IN ('greenhouse.io','lever.co','ashbyhq.com','workable.com') OR o.authority GLOB '*.greenhouse.io' OR o.authority GLOB '*.lever.co' OR o.authority GLOB '*.ashbyhq.com' OR o.authority GLOB '*.workable.com') ORDER BY o.score DESC,o.created_at ASC LIMIT ?"
        };
        Ok(sqlx::query_as(query)
            .bind(threshold)
            .bind(limit)
            .fetch_all(pool)
            .await?)
    }

    /// Preserve source aliases and freshness without changing reviewed descriptions/forms.
    /// The write lock covers lookup, insertion and aliases, including concurrent processes.
    pub async fn observe(pool: &Pool<Sqlite>, opp: &Opportunity) -> Result<bool, StoreError> {
        let key = discovery_identity(opp);
        let source = opp.source.as_str();
        let alias = opp
            .source_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(|id| format!("source:{source}:{id}"));
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        let mut existing: Option<String> = None;
        if let Some(alias) = &alias {
            existing = sqlx::query_scalar(
                "SELECT opportunity_id FROM discovery_observations WHERE identity=?",
            )
            .bind(alias)
            .fetch_optional(&mut *tx)
            .await?;
        }
        // Older databases may have source records created before observation aliases existed.
        if existing.is_none() {
            if let Some(source_id) = &opp.source_id {
                existing = sqlx::query_scalar(
                    "SELECT id FROM opportunities WHERE source=? AND source_id=?",
                )
                .bind(&source)
                .bind(source_id)
                .fetch_optional(&mut *tx)
                .await?;
            }
        }
        if existing.is_none() {
            existing = sqlx::query_scalar(
                "SELECT opportunity_id FROM discovery_observations WHERE identity=?",
            )
            .bind(&key)
            .fetch_optional(&mut *tx)
            .await?;
        }
        if existing.is_none() {
            existing = sqlx::query_scalar("SELECT id FROM opportunities WHERE id=?")
                .bind(opp.id.to_string())
                .fetch_optional(&mut *tx)
                .await?;
        }
        let inserted = existing.is_none();
        let id = existing.unwrap_or_else(|| opp.id.to_string());
        if inserted {
            sqlx::query("INSERT INTO opportunities (id,title,company,url,description,location,remote,source,source_id,stage,score,score_reasons,tags,raw_data,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
                .bind(&id).bind(&opp.title).bind(&opp.company).bind(&opp.url).bind(&opp.description)
                .bind(&opp.location).bind(opp.remote).bind(&source).bind(&opp.source_id)
                .bind(opp.stage.as_str()).bind(opp.score).bind(serde_json::to_string(&opp.score_reasons)?)
                .bind(serde_json::to_string(&opp.tags)?).bind(opp.raw_data.as_ref().map(|d|d.to_string()))
                .bind(opp.created_at.to_rfc3339()).bind(opp.updated_at.to_rfc3339()).execute(&mut *tx).await?;
        }
        for identity in std::iter::once(&key).chain(alias.as_ref()) {
            sqlx::query("INSERT INTO discovery_observations(identity,opportunity_id,source) VALUES(?,?,?) ON CONFLICT(identity) DO UPDATE SET last_seen_at=datetime('now')")
                .bind(identity).bind(&id).bind(&source).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(inserted)
    }

    /// Get opportunities by stage.
    pub async fn by_stage(
        pool: &Pool<Sqlite>,
        stage: OpportunityStage,
    ) -> Result<Vec<OpportunityRow>, StoreError> {
        Self::by_stage_limit(pool, stage, 500).await
    }

    /// Select ready work before applying the batch limit, so backed-off items never starve a queue.
    pub async fn ready_by_stage_limit(
        pool: &Pool<Sqlite>,
        stage: OpportunityStage,
        limit: i64,
    ) -> Result<Vec<OpportunityRow>, StoreError> {
        Ok(sqlx::query_as("SELECT o.* FROM opportunities o WHERE o.stage=? AND NOT EXISTS (SELECT 1 FROM pipeline_state p WHERE p.opportunity_id=o.id AND p.next_retry_at IS NOT NULL AND datetime(p.next_retry_at)>datetime('now')) ORDER BY o.score DESC NULLS LAST,o.rowid ASC LIMIT ?")
            .bind(stage.as_str()).bind(limit).fetch_all(pool).await?)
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
            return Err(StoreError::NotFound(format!(
                "Opportunity {} not found",
                id
            )));
        }
        Ok(())
    }

    /// Persist model-matched skills as learning features independently of source tags.
    pub async fn update_skill_tags(
        pool: &Pool<Sqlite>,
        id: &str,
        source_tags: &[String],
        skills: &[String],
    ) -> Result<(), StoreError> {
        let mut tags: Vec<String> = source_tags
            .iter()
            .filter(|tag| !tag.starts_with("skill:"))
            .cloned()
            .collect();
        tags.extend(
            skills
                .iter()
                .map(|skill| format!("skill:{}", skill.trim().to_lowercase())),
        );
        tags.sort();
        tags.dedup();
        sqlx::query("UPDATE opportunities SET tags=? WHERE id=?")
            .bind(serde_json::to_string(&tags)?)
            .bind(id)
            .execute(pool)
            .await?;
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
            return Err(StoreError::NotFound(format!(
                "Opportunity {} not found",
                id
            )));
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

fn normalized(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn discovery_identity(opp: &Opportunity) -> String {
    // Company + title + location works across syndicated boards and ignores punctuation.
    // Location is retained so two separately advertised offices do not collapse.
    format!(
        "job:{}|{}|{}",
        normalized(&opp.company),
        normalized(&opp.title),
        normalized(opp.location.as_deref().unwrap_or(""))
    )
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

        assert!(OpportunityRepo::exists_by_company_and_title(
            db.pool(),
            "acme ai",
            "Rust Engineer"
        )
        .await
        .unwrap());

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

#[cfg(test)]
mod observation_tests {
    use super::*;
    use crate::Database;

    #[tokio::test]
    async fn renamed_source_ids_and_cross_source_aliases_share_one_record() {
        let db = Database::in_memory().await.unwrap();
        let mut original = Opportunity::new("Rust Engineer", "Acme, Inc.", SourceKind::Greenhouse);
        original.source_id = Some("gh-1".into());
        original.location = Some("Remote".into());
        assert!(OpportunityRepo::observe(db.pool(), &original)
            .await
            .unwrap());
        let mut renamed = original.clone();
        renamed.id = Id::new();
        renamed.title = "Senior Rust Engineer".into();
        assert!(!OpportunityRepo::observe(db.pool(), &renamed).await.unwrap());
        let mut syndicated =
            Opportunity::new("Senior Rust Engineer", "ACME INC", SourceKind::Lever);
        syndicated.source_id = Some("lever-99".into());
        syndicated.location = Some(" remote ".into());
        assert!(!OpportunityRepo::observe(db.pool(), &syndicated)
            .await
            .unwrap());
        let mut renamed_syndication = syndicated.clone();
        renamed_syndication.title = "Staff Rust Engineer".into();
        assert!(!OpportunityRepo::observe(db.pool(), &renamed_syndication)
            .await
            .unwrap());
        assert_eq!(OpportunityRepo::count_total(db.pool()).await.unwrap(), 1);
        let original = OpportunityRepo::get_by_id(db.pool(), &original.id.to_string())
            .await
            .unwrap();
        assert_eq!(original.title, "Rust Engineer"); // Preserve the reviewed snapshot.
        let aliases: Vec<String> =
            sqlx::query_scalar("SELECT DISTINCT opportunity_id FROM discovery_observations")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(aliases, vec![original.id]);
    }

    #[tokio::test]
    async fn legacy_source_records_are_backfilled_with_both_aliases() {
        let db = Database::in_memory().await.unwrap();
        let mut original = Opportunity::new("Engineer", "Legacy", SourceKind::Greenhouse);
        original.source_id = Some("old-id".into());
        assert!(OpportunityRepo::insert(db.pool(), &original).await.unwrap());
        original.title = "Renamed engineer".into();
        assert!(!OpportunityRepo::observe(db.pool(), &original)
            .await
            .unwrap());
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM discovery_observations")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(count, 2);
    }

    #[tokio::test]
    async fn simultaneous_syndicated_observations_insert_only_one_opportunity() {
        // Separate connections exercise SQLite's cross-process write serialization.
        let path =
            std::env::temp_dir().join(format!("get-hired-discovery-{}.db", uuid::Uuid::new_v4()));
        let db = Database::new(path.to_str().unwrap()).await.unwrap();
        let mut one = Opportunity::new("Rust Engineer", "Concurrent Co", SourceKind::Greenhouse);
        one.source_id = Some("gh-concurrent".into());
        let mut two = Opportunity::new("Rust Engineer", "Concurrent Co", SourceKind::Lever);
        two.source_id = Some("lever-concurrent".into());
        let (a, b) = tokio::join!(
            OpportunityRepo::observe(db.pool(), &one),
            OpportunityRepo::observe(db.pool(), &two)
        );
        assert_ne!(a.unwrap(), b.unwrap());
        assert_eq!(OpportunityRepo::count_total(db.pool()).await.unwrap(), 1);
        let observations: i64 = sqlx::query_scalar("SELECT count(*) FROM discovery_observations")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(observations, 3);
        db.close().await;
        tokio::fs::remove_file(path).await.unwrap();
    }
}

#[cfg(test)]
mod ready_queue_tests {
    use super::*;
    use crate::{
        repos::{ContactRepo, PipelineStateRepo},
        Database,
    };
    use get_hired_core::types::Contact;

    #[tokio::test]
    async fn backed_off_items_are_excluded_before_the_stage_batch_limit() {
        let db = Database::in_memory().await.unwrap();
        let first = Opportunity::new("Old unavailable", "Old", SourceKind::Manual);
        let ready = Opportunity::new("Ready", "New", SourceKind::Manual);
        OpportunityRepo::insert(db.pool(), &first).await.unwrap();
        OpportunityRepo::insert(db.pool(), &ready).await.unwrap();
        PipelineStateRepo::upsert(
            db.pool(),
            &first.id.to_string(),
            "discovered",
            50,
            Some("network"),
            Some("2099-01-01T00:00:00Z"),
        )
        .await
        .unwrap();
        let rows =
            OpportunityRepo::ready_by_stage_limit(db.pool(), OpportunityStage::Discovered, 1)
                .await
                .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, ready.id.to_string());
        PipelineStateRepo::upsert(
            db.pool(),
            &first.id.to_string(),
            "discovered",
            50,
            Some("network"),
            Some("2000-01-01T00:00:00Z"),
        )
        .await
        .unwrap();
        let rows =
            OpportunityRepo::ready_by_stage_limit(db.pool(), OpportunityStage::Discovered, 1)
                .await
                .unwrap();
        assert_eq!(rows[0].id, first.id.to_string()); // Large retry counts do not permanently disable work.
    }

    #[tokio::test]
    async fn unsupported_urls_and_backoff_do_not_starve_supported_applications() {
        let db = Database::in_memory().await.unwrap();
        let mut valid_id = String::new();
        for (company, url, score, backoff) in [
            ("Company page", "https://example.com", 0.99, false),
            (
                "Spoofed domain",
                "https://jobs.lever.co.evil.test/a",
                0.98,
                false,
            ),
            (
                "Path spoof",
                "https://evil.test/jobs.lever.co/a",
                0.97,
                false,
            ),
            ("Insecure", "http://jobs.lever.co/a", 0.96, false),
            ("Backoff", "https://jobs.lever.co/backoff", 0.95, true),
            ("Ready", "https://jobs.lever.co/ready", 0.8, false),
        ] {
            let mut opp = Opportunity::new("Engineer", company, SourceKind::Manual);
            opp.url = Some(url.into());
            opp.score = Some(score);
            opp.stage = OpportunityStage::Scored;
            OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
            if backoff {
                PipelineStateRepo::upsert(
                    db.pool(),
                    &opp.id.to_string(),
                    "scored",
                    2,
                    Some("network"),
                    Some("2099-01-01"),
                )
                .await
                .unwrap();
            }
            if company == "Ready" {
                valid_id = opp.id.to_string();
            }
        }
        let rows = OpportunityRepo::workflow_candidates(db.pool(), 0.7, 1, false)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, valid_id);
    }

    #[tokio::test]
    async fn workable_urls_are_admitted_to_application_queue_while_spoofs_are_rejected() {
        let db = Database::in_memory().await.unwrap();
        let mut expected_ids = Vec::new();
        for (company, url, score, expected) in [
            (
                "Spoofed Workable",
                "https://apply.workable.com.evil.test/acme/j/SC01/",
                0.99,
                false,
            ),
            (
                "Path spoof Workable",
                "https://evil.test/apply.workable.com/acme/j/SC01/",
                0.98,
                false,
            ),
            (
                "Insecure Workable",
                "http://apply.workable.com/acme/j/SC01/",
                0.97,
                false,
            ),
            (
                "Workable Subdomain",
                "https://apply.workable.com/acme/j/SC01/",
                0.90,
                true,
            ),
            ("Workable Apex", "https://workable.com/j/SC02/", 0.85, true),
        ] {
            let mut opp = Opportunity::new("Engineer", company, SourceKind::Workable);
            opp.url = Some(url.into());
            opp.score = Some(score);
            opp.stage = OpportunityStage::Scored;
            OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
            if expected {
                expected_ids.push(opp.id.to_string());
            }
        }
        let rows = OpportunityRepo::workflow_candidates(db.pool(), 0.7, 10, false)
            .await
            .unwrap();
        let got_ids: Vec<String> = rows.into_iter().map(|r| r.id).collect();
        assert_eq!(got_ids, expected_ids);
    }

    #[tokio::test]
    async fn outreach_requires_a_reachable_contact_before_the_batch_limit() {
        let db = Database::in_memory().await.unwrap();
        let mut unreachable = Opportunity::new("Engineer", "No contact", SourceKind::Manual);
        unreachable.score = Some(0.99);
        unreachable.stage = OpportunityStage::Researched;
        let mut reachable = Opportunity::new("Engineer", "Contact", SourceKind::Manual);
        reachable.score = Some(0.8);
        reachable.stage = OpportunityStage::Researched;
        for opp in [&unreachable, &reachable] {
            OpportunityRepo::insert(db.pool(), opp).await.unwrap();
            sqlx::query("INSERT INTO dossiers(opportunity_id) VALUES(?)")
                .bind(opp.id.to_string())
                .execute(db.pool())
                .await
                .unwrap();
        }
        let mut contact = Contact::new("Founder");
        contact.linkedin = Some("https://www.linkedin.com/in/founder".into());
        ContactRepo::upsert(db.pool(), &contact).await.unwrap();
        ContactRepo::link_to_opportunity(
            db.pool(),
            &reachable.id.to_string(),
            &contact.id.to_string(),
        )
        .await
        .unwrap();
        let rows = OpportunityRepo::workflow_candidates(db.pool(), 0.7, 1, true)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, reachable.id.to_string());
    }
}
