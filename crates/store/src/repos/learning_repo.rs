//! Durable observation checkpoints, source-backed profile updates, and bounded feedback.
use crate::error::StoreError;
use get_hired_core::{evidence::Evidence, profile::UserProfile, types::Opportunity};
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
#[derive(Debug, sqlx::FromRow, Serialize)]
pub struct ProfileVersion {
    pub id: i64,
    pub profile_id: String,
    pub source: String,
    pub data: String,
    pub created_at: String,
}
#[derive(Debug, sqlx::FromRow, Serialize)]
pub struct CareerSuggestion {
    pub id: i64,
    pub message: String,
    pub delivered: bool,
    pub created_at: String,
}
pub struct LearningRepo;
impl LearningRepo {
    /// Pending work must be reviewable by a newly linked notification recipient.
    pub async fn reset_notification_markers(pool: &Pool<Sqlite>) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM monitor_state WHERE key LIKE 'review:%' OR key LIKE 'notified:%' OR key LIKE 'question:%' OR key LIKE 'captcha:%' OR key LIKE 'attention:%'")
            .execute(pool).await?;
        Ok(())
    }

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

    pub async fn remember_chat_note(
        pool: &Pool<Sqlite>,
        key: &str,
        note: &str,
    ) -> Result<bool, StoreError> {
        Ok(sqlx::query(
            "INSERT INTO monitor_state(key,value) VALUES(?,json_array(?)) \
             ON CONFLICT(key) DO UPDATE SET value=json_insert(value,'$[#]',?),updated_at=datetime('now') \
             WHERE json_array_length(value)<16 AND NOT EXISTS (SELECT 1 FROM json_each(value) WHERE json_each.value=?)",
        ).bind(key).bind(note).bind(note).bind(note).execute(pool).await?.rows_affected() > 0)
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
        sqlx::query("INSERT INTO profile_versions(profile_id,source,data) SELECT id,?,data FROM user_profile WHERE NOT EXISTS (SELECT 1 FROM profile_versions WHERE profile_id=user_profile.id AND data=user_profile.data)")
            .bind("before resume refresh").execute(&mut *tx).await?;
        sqlx::query("INSERT INTO profile_versions(profile_id,source,data) VALUES(?,?,?)")
            .bind(profile.id.to_string())
            .bind(key)
            .bind(serde_json::to_string(profile)?)
            .execute(&mut *tx)
            .await?;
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
        // Prepared and human-skipped work keeps its review state.
        rescore_in_transaction(&mut tx).await?;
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
        if !matches!(
            choice,
            "prefer"
                | "avoid"
                | "approve"
                | "skip"
                | "edit"
                | "replied"
                | "interviewed"
                | "offer"
                | "rejected"
                | "withdrawn"
        ) {
            return Err(StoreError::Database(sqlx::Error::Protocol(
                "Unknown feedback choice".into(),
            )));
        }
        // Resolve company from persisted opportunity, never from untrusted feedback text.
        sqlx::query("INSERT INTO user_feedback(profile_id,subject_id,opportunity_id,company,choice,details) SELECT ?,?,id,company,?,? FROM opportunities WHERE id=? ON CONFLICT(profile_id,subject_id) DO UPDATE SET choice=excluded.choice,details=COALESCE(excluded.details,user_feedback.details),updated_at=datetime('now')")
            .bind(profile_id).bind(subject).bind(choice).bind(details).bind(opp).execute(pool).await?;
        if choice == "edit" {
            if let Some(body) = details {
                sqlx::query("INSERT INTO draft_style_examples(profile_id,subject_id,body) VALUES(?,?,?) ON CONFLICT(profile_id,subject_id) DO UPDATE SET body=excluded.body,updated_at=datetime('now')")
                    .bind(profile_id).bind(subject).bind(body.chars().take(4000).collect::<String>()).execute(pool).await?;
            }
        }

        if matches!(choice, "prefer" | "interviewed" | "offer") {
            if let Some(title) =
                sqlx::query_scalar::<_, String>("SELECT title FROM opportunities WHERE id=?")
                    .bind(opp)
                    .fetch_optional(pool)
                    .await?
            {
                Self::suggest(pool,profile_id,&format!("learned-role:{opp}:{choice}"),
                    &format!("Your {choice} feedback on {title} suggests exploring similar roles at other companies. Matching will use this as a bounded preference signal alongside your explicit constraints.")).await?;
            }
        }

        Ok(())
    }
    pub async fn list(pool: &Pool<Sqlite>, profile: &str) -> Result<Vec<Feedback>, StoreError> {
        Ok(sqlx::query_as("SELECT subject_id,opportunity_id,company,choice,details FROM user_feedback WHERE profile_id=? ORDER BY updated_at DESC, rowid DESC")
            .bind(profile).fetch_all(pool).await?)
    }
    pub async fn reset(pool: &Pool<Sqlite>, profile: &str) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM draft_style_examples WHERE profile_id=?")
            .bind(profile)
            .execute(pool)
            .await?;
        sqlx::query("DELETE FROM user_feedback WHERE profile_id=?")
            .bind(profile)
            .execute(pool)
            .await?;
        Ok(())
    }
    pub async fn rescore_unprepared(pool: &Pool<Sqlite>) -> Result<u64, StoreError> {
        let mut tx = pool.begin().await?;
        let count = rescore_in_transaction(&mut tx).await?;
        tx.commit().await?;
        Ok(count)
    }
    pub async fn history(
        pool: &Pool<Sqlite>,
        profile: &str,
    ) -> Result<Vec<ProfileVersion>, StoreError> {
        Ok(sqlx::query_as("SELECT id,profile_id,source,data,created_at FROM profile_versions WHERE profile_id=? ORDER BY id DESC LIMIT 100")
            .bind(profile).fetch_all(pool).await?)
    }
    pub async fn suggest(
        pool: &Pool<Sqlite>,
        profile: &str,
        fingerprint: &str,
        message: &str,
    ) -> Result<bool, StoreError> {
        Ok(sqlx::query("INSERT OR IGNORE INTO career_suggestions(profile_id,fingerprint,message) VALUES(?,?,?)")
            .bind(profile).bind(fingerprint).bind(message).execute(pool).await?.rows_affected()>0)
    }
    pub async fn suggestions(
        pool: &Pool<Sqlite>,
        profile: &str,
    ) -> Result<Vec<CareerSuggestion>, StoreError> {
        Ok(sqlx::query_as("SELECT id,message,delivered,created_at FROM career_suggestions WHERE profile_id=? ORDER BY id DESC LIMIT 100")
            .bind(profile).fetch_all(pool).await?)
    }
    pub async fn pending_suggestions(
        pool: &Pool<Sqlite>,
        profile: &str,
    ) -> Result<Vec<CareerSuggestion>, StoreError> {
        Ok(sqlx::query_as("SELECT id,message,delivered,created_at FROM career_suggestions WHERE profile_id=? AND delivered=0 ORDER BY id ASC LIMIT 100").bind(profile).fetch_all(pool).await?)
    }
    pub async fn mark_delivered(pool: &Pool<Sqlite>, id: i64) -> Result<(), StoreError> {
        sqlx::query("UPDATE career_suggestions SET delivered=1 WHERE id=?")
            .bind(id)
            .execute(pool)
            .await?;
        Ok(())
    }
    /// Exact edited examples teach phrasing only; callers must independently verify every claim.
    pub async fn draft_style(pool: &Pool<Sqlite>, profile: &str) -> Result<String, StoreError> {
        let edits: Vec<String> = sqlx::query_scalar("SELECT body FROM draft_style_examples WHERE profile_id=? ORDER BY updated_at DESC LIMIT 5")
            .bind(profile).fetch_all(pool).await?;
        Ok(edits
            .into_iter()
            .map(|e| e.chars().take(1500).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n---\n"))
    }
    /// Company, title tokens, and tagged skills generalize across employers without overruling policy.
    pub async fn opportunity_adjustment(
        pool: &Pool<Sqlite>,
        profile: &str,
        opportunity: &Opportunity,
    ) -> Result<f64, StoreError> {
        let rows: Vec<(String,String,String,String,Option<String>)> = sqlx::query_as("SELECT f.subject_id,f.opportunity_id,f.choice,o.title,o.tags FROM user_feedback f JOIN opportunities o ON o.id=f.opportunity_id WHERE f.profile_id=? ORDER BY f.updated_at DESC,f.rowid DESC")
            .bind(profile).fetch_all(pool).await?;
        let mut rows = rows;
        rows.sort_by_key(|r| !r.0.starts_with("explicit:"));
        let mut seen = std::collections::HashSet::new();
        let title = tokens(&opportunity.title);
        let tags = opportunity
            .tags
            .iter()
            .map(|t| t.to_lowercase())
            .collect::<std::collections::HashSet<_>>();
        let mut learned = 0.0_f64;
        for (_, id, choice, other_title, other_tags) in rows {
            if choice == "edit" || !seen.insert(id) {
                continue;
            }
            let other = tokens(&other_title);
            let role_overlap = title.intersection(&other).count() as f64
                / title.len().max(other.len()).max(1) as f64;
            let other_tags: Vec<String> = other_tags
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            let skill_overlap = other_tags
                .iter()
                .filter(|s| tags.contains(&s.to_lowercase()))
                .count() as f64
                / tags.len().max(1) as f64;
            let signal = match choice.as_str() {
                "offer" => 0.05,
                "interviewed" => 0.04,
                "replied" | "prefer" | "approve" => 0.02,
                "avoid" | "skip" | "withdrawn" => -0.02,
                "rejected" => -0.01,
                _ => 0.0,
            };
            learned += signal * (role_overlap * 0.7 + skill_overlap.min(1.0) * 0.3);
        }
        Ok(
            (Self::adjustment(pool, profile, &opportunity.company).await?
                + learned.clamp(-0.1, 0.1))
            .clamp(-0.2, 0.2),
        )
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
                    "prefer" | "approve" | "replied" | "interviewed" | "offer" => 0.03,
                    "avoid" | "skip" | "withdrawn" => -0.03,
                    "rejected" => -0.01,
                    _ => 0.0,
                };
            }
        }
        Ok(total.clamp(-0.15, 0.15))
    }
}

pub(crate) async fn rescore_in_transaction(
    tx: &mut sqlx::Transaction<'_, Sqlite>,
) -> Result<u64, StoreError> {
    // Capture eligible IDs before replacing below_threshold, which distinguishes automatic
    // low scores from explicit user skips. Reviewed forms and drafts remain immutable.
    let ids:Vec<String>=sqlx::query_scalar("UPDATE opportunities SET stage='discovered',score=NULL,score_reasons=NULL WHERE (stage IN ('scored','researched') OR (stage='skipped' AND EXISTS(SELECT 1 FROM pipeline_state p WHERE p.opportunity_id=opportunities.id AND p.current_stage='below_threshold'))) AND NOT EXISTS(SELECT 1 FROM drafts WHERE opportunity_id=opportunities.id) AND NOT EXISTS(SELECT 1 FROM applications WHERE opportunity_id=opportunities.id) RETURNING id").fetch_all(&mut **tx).await?;
    for id in &ids {
        sqlx::query("UPDATE pipeline_state SET current_stage='discovered',retry_count=0,last_error=NULL,next_retry_at=NULL,updated_at=datetime('now') WHERE opportunity_id=?").bind(id).execute(&mut **tx).await?;
    }
    Ok(ids.len() as u64)
}

fn tokens(text: &str) -> std::collections::HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|s| {
            s.len() > 2
                && !matches!(
                    s.as_str(),
                    "the" | "and" | "for" | "senior" | "junior" | "lead" | "engineer" | "developer"
                )
        })
        .collect()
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

#[cfg(test)]
mod extended_learning_tests {
    use super::*;
    use crate::{
        repos::{OpportunityRepo, ProfileRepo},
        Database,
    };
    use get_hired_core::types::SourceKind;

    #[tokio::test]
    async fn outcome_learning_generalizes_and_remains_scoped_and_bounded() {
        let db = Database::in_memory().await.unwrap();
        let mut old = Opportunity::new("Rust backend engineer", "First", SourceKind::Manual);
        old.tags = vec!["Rust".into()];
        OpportunityRepo::insert(db.pool(), &old).await.unwrap();
        LearningRepo::record(
            db.pool(),
            "p",
            "outcome",
            &old.id.to_string(),
            "interviewed",
            None,
        )
        .await
        .unwrap();
        let mut next = Opportunity::new("Rust backend developer", "Other", SourceKind::Manual);
        next.tags = vec!["Rust".into()];
        let delta = LearningRepo::opportunity_adjustment(db.pool(), "p", &next)
            .await
            .unwrap();
        assert!(delta > 0.0 && delta <= 0.2);
        assert_eq!(
            LearningRepo::opportunity_adjustment(db.pool(), "other", &next)
                .await
                .unwrap(),
            0.0
        );
        LearningRepo::record(
            db.pool(),
            "p",
            "draft-edit",
            &old.id.to_string(),
            "edit",
            Some("Please keep this concise."),
        )
        .await
        .unwrap();
        assert!(LearningRepo::draft_style(db.pool(), "p")
            .await
            .unwrap()
            .contains("keep this concise"));
        LearningRepo::record(
            db.pool(),
            "p",
            "draft-edit",
            &old.id.to_string(),
            "approve",
            None,
        )
        .await
        .unwrap();
        assert!(LearningRepo::draft_style(db.pool(), "p")
            .await
            .unwrap()
            .contains("keep this concise"));
        assert!(LearningRepo::record(
            db.pool(),
            "p",
            "bad",
            &old.id.to_string(),
            "not-a-choice",
            None
        )
        .await
        .is_err());
    }

    #[tokio::test]
    async fn profile_history_and_suggestions_survive_changes_without_duplicate_delivery() {
        let db = Database::in_memory().await.unwrap();
        let mut profile = UserProfile::new("Ada", "ada@example.com");
        ProfileRepo::save(db.pool(), &profile).await.unwrap();
        profile.skills.push("Rust".into());
        ProfileRepo::save(db.pool(), &profile).await.unwrap();
        ProfileRepo::save(db.pool(), &profile).await.unwrap();
        let id = profile.id.to_string();
        assert_eq!(
            LearningRepo::history(db.pool(), &id).await.unwrap().len(),
            2
        );
        assert!(LearningRepo::suggest(
            db.pool(),
            &id,
            "new-evidence",
            "Highlight the Rust project"
        )
        .await
        .unwrap());
        assert!(
            !LearningRepo::suggest(db.pool(), &id, "new-evidence", "Duplicate")
                .await
                .unwrap()
        );
        let suggestions = LearningRepo::suggestions(db.pool(), &id).await.unwrap();
        assert_eq!(suggestions.len(), 1);
        assert!(!suggestions[0].delivered);
        LearningRepo::mark_delivered(db.pool(), suggestions[0].id)
            .await
            .unwrap();
        assert!(LearningRepo::suggestions(db.pool(), &id).await.unwrap()[0].delivered);
    }
}

#[cfg(test)]
mod rescore_tests {
    use super::*;
    use crate::{
        repos::{OpportunityRepo, PipelineStateRepo},
        Database,
    };
    use get_hired_core::types::{Opportunity, OpportunityStage, SourceKind};
    #[tokio::test]
    async fn profile_refresh_requeues_unprepared_candidates_and_clears_stale_retry_backoff() {
        let db = Database::in_memory().await.unwrap();
        let mut fresh = Opportunity::new("Rust engineer", "Fresh", SourceKind::Manual);
        fresh.stage = OpportunityStage::Scored;
        fresh.score = Some(0.8);
        OpportunityRepo::insert(db.pool(), &fresh).await.unwrap();
        PipelineStateRepo::upsert(
            db.pool(),
            &fresh.id.to_string(),
            "scored",
            4,
            Some("old error"),
            Some("2099-01-01"),
        )
        .await
        .unwrap();
        let mut prepared = Opportunity::new("Rust engineer", "Prepared", SourceKind::Manual);
        prepared.stage = OpportunityStage::Researched;
        prepared.score = Some(0.9);
        OpportunityRepo::insert(db.pool(), &prepared).await.unwrap();
        sqlx::query("INSERT INTO applications(id,opportunity_id,platform,status) VALUES('app',?,'manual','pending_approval')").bind(prepared.id.to_string()).execute(db.pool()).await.unwrap();
        assert_eq!(
            LearningRepo::rescore_unprepared(db.pool()).await.unwrap(),
            1
        );
        let fresh = OpportunityRepo::get_by_id(db.pool(), &fresh.id.to_string())
            .await
            .unwrap();
        assert_eq!(fresh.stage, "discovered");
        assert!(fresh.score.is_none());
        let state = PipelineStateRepo::get(db.pool(), &fresh.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.retry_count, 0);
        assert!(state.last_error.is_none());
        assert!(state.next_retry_at.is_none());
        let prepared = OpportunityRepo::get_by_id(db.pool(), &prepared.id.to_string())
            .await
            .unwrap();
        assert_eq!(prepared.stage, "researched");
        assert_eq!(prepared.score, Some(0.9));
    }
}

#[cfg(test)]
mod below_threshold_tests {
    use super::*;
    use crate::{
        repos::{OpportunityRepo, PipelineStateRepo},
        Database,
    };
    use get_hired_core::types::{OpportunityStage, SourceKind};
    #[tokio::test]
    async fn profile_changes_reconsider_automatic_low_scores_and_preserve_human_skips() {
        let db = Database::in_memory().await.unwrap();
        let mut automatic = Opportunity::new("Rust engineer", "Auto", SourceKind::Manual);
        automatic.stage = OpportunityStage::Skipped;
        automatic.score = Some(0.4);
        let mut human = Opportunity::new("Rust engineer", "Human", SourceKind::Manual);
        human.stage = OpportunityStage::Skipped;
        human.score = Some(0.8);
        for opp in [&automatic, &human] {
            OpportunityRepo::insert(db.pool(), opp).await.unwrap();
        }
        PipelineStateRepo::mark_clean(db.pool(), &automatic.id.to_string(), "below_threshold")
            .await
            .unwrap();
        PipelineStateRepo::mark_clean(db.pool(), &human.id.to_string(), "skipped")
            .await
            .unwrap();
        assert_eq!(
            LearningRepo::rescore_unprepared(db.pool()).await.unwrap(),
            1
        );
        let automatic = OpportunityRepo::get_by_id(db.pool(), &automatic.id.to_string())
            .await
            .unwrap();
        assert_eq!(automatic.stage, "discovered");
        assert!(automatic.score.is_none());
        let state = PipelineStateRepo::get(db.pool(), &automatic.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.current_stage, "discovered");
        let human = OpportunityRepo::get_by_id(db.pool(), &human.id.to_string())
            .await
            .unwrap();
        assert_eq!(human.stage, "skipped");
        assert_eq!(human.score, Some(0.8));
    }
}
