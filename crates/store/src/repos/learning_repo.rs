//! Durable observation checkpoints, source-backed profile updates, and bounded feedback.
use crate::error::StoreError;
use get_hired_core::{evidence::Evidence, profile::UserProfile};
use serde::Serialize;
use sqlx::{Pool, Sqlite};

#[derive(Debug, sqlx::FromRow, Serialize)]
pub struct Feedback {
    pub subject_id: String,
    pub opportunity_id: String,
    pub company: String,
    pub choice: String,
    pub details: Option<String>,
}
pub struct LearningRepo;
impl LearningRepo {
    pub async fn state(pool: &Pool<Sqlite>, key: &str) -> Result<Option<String>, StoreError> {
        Ok(
            sqlx::query_scalar("SELECT value FROM monitor_state WHERE key=?")
                .bind(key)
                .fetch_optional(pool)
                .await?,
        )
    }
    pub async fn set_state(pool: &Pool<Sqlite>, key: &str, value: &str) -> Result<(), StoreError> {
        sqlx::query("INSERT INTO monitor_state(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=datetime('now')")
            .bind(key).bind(value).execute(pool).await?;
        Ok(())
    }
    /// Evidence and checkpoint commit together; repeat observations keep stable evidence IDs.
    pub async fn observe(
        pool: &Pool<Sqlite>,
        key: &str,
        value: &str,
        evidence: &Evidence,
    ) -> Result<bool, StoreError> {
        let mut tx = pool.begin().await?;
        let old: Option<String> = sqlx::query_scalar("SELECT value FROM monitor_state WHERE key=?")
            .bind(key)
            .fetch_optional(&mut *tx)
            .await?;
        let exists: i64 = sqlx::query_scalar("SELECT count(*) FROM evidence WHERE source=?")
            .bind(&evidence.source)
            .fetch_one(&mut *tx)
            .await?;
        if old.as_deref() == Some(value) && exists > 0 {
            return Ok(false);
        }
        let existing: Option<String> =
            sqlx::query_scalar("SELECT id FROM evidence WHERE source=? LIMIT 1")
                .bind(&evidence.source)
                .fetch_optional(&mut *tx)
                .await?;
        sqlx::query("DELETE FROM evidence WHERE source=?")
            .bind(&evidence.source)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO evidence(id,category,claim,source,details) VALUES(?,?,?,?,?)")
            .bind(existing.unwrap_or_else(|| evidence.id.to_string()))
            .bind(evidence.category.as_str())
            .bind(&evidence.claim)
            .bind(&evidence.source)
            .bind(&evidence.details)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO monitor_state(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=datetime('now')")
            .bind(key).bind(value).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(true)
    }
    /// Replace resume evidence without losing independent GitHub observations.
    pub async fn refresh_resume(
        pool: &Pool<Sqlite>,
        key: &str,
        content: &str,
        profile: &UserProfile,
    ) -> Result<(), StoreError> {
        let mut tx = pool.begin().await?;
        sqlx::query("DELETE FROM user_profile")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO user_profile(id,data) VALUES(?,?)")
            .bind(profile.id.to_string())
            .bind(serde_json::to_string(profile)?)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM evidence WHERE source NOT LIKE 'github:%'")
            .execute(&mut *tx)
            .await?;
        for e in &profile.evidence_bank.entries {
            sqlx::query("INSERT INTO evidence(id,category,claim,source,details) VALUES(?,?,?,?,?)")
                .bind(e.id.to_string())
                .bind(e.category.as_str())
                .bind(&e.claim)
                .bind(&e.source)
                .bind(&e.details)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("INSERT INTO monitor_state(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=datetime('now')")
            .bind(key).bind(content).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn record(
        pool: &Pool<Sqlite>,
        profile_id: &str,
        subject: &str,
        opp: &str,
        choice: &str,
        details: Option<&str>,
    ) -> Result<(), StoreError> {
        // Resolve company from persisted opportunity, never from untrusted feedback text.
        sqlx::query("INSERT INTO user_feedback(profile_id,subject_id,opportunity_id,company,choice,details) SELECT ?,?,id,company,?,? FROM opportunities WHERE id=? ON CONFLICT(profile_id,subject_id) DO UPDATE SET choice=excluded.choice,details=COALESCE(excluded.details,user_feedback.details),updated_at=datetime('now')")
            .bind(profile_id).bind(subject).bind(choice).bind(details).bind(opp).execute(pool).await?;
        Ok(())
    }
    pub async fn list(pool: &Pool<Sqlite>, profile: &str) -> Result<Vec<Feedback>, StoreError> {
        Ok(sqlx::query_as("SELECT subject_id,opportunity_id,company,choice,details FROM user_feedback WHERE profile_id=? ORDER BY updated_at DESC, rowid DESC")
            .bind(profile).fetch_all(pool).await?)
    }
    pub async fn reset(pool: &Pool<Sqlite>, profile: &str) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM user_feedback WHERE profile_id=?")
            .bind(profile)
            .execute(pool)
            .await?;
        Ok(())
    }
    /// One latest signal per opportunity; bounded influence cannot overpower explicit constraints.
    pub async fn adjustment(
        pool: &Pool<Sqlite>,
        profile: &str,
        company: &str,
    ) -> Result<f64, StoreError> {
        let rows = Self::list(pool, profile).await?;
        let mut seen = std::collections::HashSet::new();
        let mut total: f64 = 0.0;
        let mut rows = rows;
        rows.sort_by_key(|r| !r.subject_id.starts_with("explicit:"));
        for r in rows {
            if r.choice == "edit" {
                continue;
            }
            if r.company.eq_ignore_ascii_case(company) && seen.insert(r.opportunity_id) {
                total += match r.choice.as_str() {
                    "prefer" | "approve" => 0.03,
                    "avoid" | "skip" => -0.03,
                    _ => 0.0,
                };
            }
        }
        Ok(total.clamp(-0.15, 0.15))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{repos::OpportunityRepo, Database};
    use get_hired_core::types::{Opportunity, SourceKind};
    #[tokio::test]
    async fn feedback_is_scoped_bounded_idempotent_and_resettable() {
        let db = Database::in_memory().await.unwrap();
        let opp = Opportunity::new("Engineer", "Acme", SourceKind::YcDirectory);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
        let id = opp.id.to_string();
        for _ in 0..3 {
            LearningRepo::record(db.pool(), "p", "draft", &id, "approve", None)
                .await
                .unwrap();
        }
        assert_eq!(LearningRepo::list(db.pool(), "p").await.unwrap().len(), 1);
        assert_eq!(
            LearningRepo::adjustment(db.pool(), "p", "ACME")
                .await
                .unwrap(),
            0.03
        );
        assert_eq!(
            LearningRepo::adjustment(db.pool(), "other", "Acme")
                .await
                .unwrap(),
            0.0
        );
        LearningRepo::record(
            db.pool(),
            "p",
            &format!("explicit:{id}"),
            &id,
            "avoid",
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            LearningRepo::adjustment(db.pool(), "p", "Acme")
                .await
                .unwrap(),
            -0.03
        );
        for i in 0..10 {
            let opp = Opportunity::new("Engineer", "Acme", SourceKind::HackerNews);
            OpportunityRepo::insert(db.pool(), &opp).await.unwrap();
            LearningRepo::record(
                db.pool(),
                "p",
                &format!("draft{i}"),
                &opp.id.to_string(),
                "skip",
                None,
            )
            .await
            .unwrap();
        }
        assert_eq!(
            LearningRepo::adjustment(db.pool(), "p", "Acme")
                .await
                .unwrap(),
            -0.15
        );
        LearningRepo::reset(db.pool(), "p").await.unwrap();
        assert_eq!(
            LearningRepo::adjustment(db.pool(), "p", "Acme")
                .await
                .unwrap(),
            0.0
        );
    }
}
