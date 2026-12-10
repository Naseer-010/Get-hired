use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::{EvidenceRow, UserProfileRow};
use crate::repos::EvidenceRepo;
use get_hired_core::profile::UserProfile;

pub struct ProfileRepo;

impl ProfileRepo {
    /// Save or update the user profile (replacing any previous singleton profile).
    pub async fn save(pool: &Pool<Sqlite>, profile: &UserProfile) -> Result<(), StoreError> {
        Self::save_impl(pool, profile, false).await
    }

    /// Commit a parsed profile, source-backed resume evidence and history as one snapshot.
    /// Same-profile ingestion retains separately collected GitHub observations.
    pub async fn save_with_evidence(
        pool: &Pool<Sqlite>,
        profile: &UserProfile,
    ) -> Result<(), StoreError> {
        Self::save_impl(pool, profile, true).await
    }

    async fn save_impl(
        pool: &Pool<Sqlite>,
        profile: &UserProfile,
        with_evidence: bool,
    ) -> Result<(), StoreError> {
        let data = serde_json::to_string(profile)?;
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        let previous_id: Option<String> = sqlx::query_scalar("SELECT id FROM user_profile LIMIT 1")
            .fetch_optional(&mut *tx)
            .await?;
        let profile_id = profile.id.to_string();
        let same_profile = previous_id.as_deref() == Some(profile_id.as_str());
        sqlx::query("INSERT INTO profile_versions(profile_id,source,data) SELECT id,'before manual update',data FROM user_profile WHERE NOT EXISTS (SELECT 1 FROM profile_versions WHERE profile_id=user_profile.id AND data=user_profile.data)")
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO profile_versions(profile_id,source,data) SELECT ?,'manual ingest',? WHERE NOT EXISTS (SELECT 1 FROM profile_versions WHERE profile_id=? AND data=?)")
            .bind(profile.id.to_string()).bind(&data).bind(profile.id.to_string()).bind(&data)
            .execute(&mut *tx).await?;
        sqlx::query("DELETE FROM user_profile")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO user_profile(id,data,updated_at) VALUES(?,?,datetime('now'))")
            .bind(profile.id.to_string())
            .bind(data)
            .execute(&mut *tx)
            .await?;
        if with_evidence {
            let delete = if same_profile {
                "DELETE FROM evidence WHERE source NOT LIKE 'github:%'"
            } else {
                "DELETE FROM evidence"
            };
            sqlx::query(delete).execute(&mut *tx).await?;
            for evidence in &profile.evidence_bank.entries {
                if same_profile && evidence.source.starts_with("github:") {
                    continue;
                }
                sqlx::query("INSERT INTO evidence(id,category,claim,source,details,embedding) VALUES(?,?,?,?,?,?)")
                    .bind(evidence.id.to_string()).bind(evidence.category.as_str()).bind(&evidence.claim)
                    .bind(&evidence.source).bind(&evidence.details)
                    .bind(evidence.embedding.as_deref().map(EvidenceRepo::encode_embedding))
                    .execute(&mut *tx).await?;
            }
            crate::repos::learning_repo::rescore_in_transaction(&mut tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Load the profile and evidence from the same SQLite snapshot, even during monitor commits.
    pub async fn load(pool: &Pool<Sqlite>) -> Result<Option<UserProfile>, StoreError> {
        let mut tx = pool.begin().await?;
        let row = sqlx::query_as::<_, UserProfileRow>("SELECT * FROM user_profile LIMIT 1")
            .fetch_optional(&mut *tx)
            .await?;
        let profile = match row {
            Some(row) => {
                let mut profile: UserProfile = serde_json::from_str(&row.data)?;
                let rows = sqlx::query_as::<_, EvidenceRow>(
                    "SELECT * FROM evidence ORDER BY created_at DESC",
                )
                .fetch_all(&mut *tx)
                .await?;
                profile.evidence_bank = EvidenceRepo::bank_from_rows(rows);
                Some(profile)
            }
            None => None,
        };
        tx.commit().await?;
        Ok(profile)
    }

    /// Delete the user profile.
    pub async fn delete(pool: &Pool<Sqlite>) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM user_profile")
            .execute(pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    #[tokio::test]
    async fn test_profile_save_load_replaces_singleton() {
        let db = Database::in_memory().await.unwrap();

        let mut p1 = UserProfile::new("Alice", "alice@example.com");
        p1.skills = vec!["Rust".to_string()];
        p1.build_evidence_bank();
        ProfileRepo::save(db.pool(), &p1).await.unwrap();
        EvidenceRepo::replace_bank(db.pool(), &p1.evidence_bank)
            .await
            .unwrap();

        let mut p2 = UserProfile::new("Bob", "bob@example.com");
        p2.skills = vec!["Go".to_string()];
        p2.build_evidence_bank();
        ProfileRepo::save(db.pool(), &p2).await.unwrap();
        EvidenceRepo::replace_bank(db.pool(), &p2.evidence_bank)
            .await
            .unwrap();

        let loaded = ProfileRepo::load(db.pool()).await.unwrap().unwrap();
        assert_eq!(loaded.name, "Bob");
        assert_eq!(loaded.evidence_bank.entries.len(), 1);

        ProfileRepo::delete(db.pool()).await.unwrap();
        assert!(ProfileRepo::load(db.pool()).await.unwrap().is_none());

        db.close().await;
    }
}

#[cfg(test)]
mod atomic_ingestion_tests {
    use super::*;
    use crate::{repos::LearningRepo, Database};
    use get_hired_core::evidence::{Evidence, EvidenceCategory};

    #[tokio::test]
    async fn profile_evidence_and_history_commit_or_rollback_together() {
        let db = Database::in_memory().await.unwrap();
        let mut profile = UserProfile::new("Ada", "ada@example.com");
        profile.skills = vec!["Rust".into()];
        profile.build_evidence_bank();
        ProfileRepo::save_with_evidence(db.pool(), &profile)
            .await
            .unwrap();
        let github = Evidence::new(
            EvidenceCategory::OpenSource,
            "Public GitHub commit",
            "github:ada:commit:1",
        );
        LearningRepo::observe(db.pool(), "commit:1", "1", &github)
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TRIGGER fail_atomic_evidence BEFORE INSERT ON evidence WHEN NEW.claim='Forbidden claim' BEGIN SELECT RAISE(ABORT,'injected evidence write failure'); END;").execute(db.pool()).await.unwrap();
        let mut next = profile.clone();
        next.name = "Changed name".into();
        next.skills = vec!["Go".into()];
        next.build_evidence_bank();
        next.evidence_bank.entries.push(Evidence::new(
            EvidenceCategory::Skill,
            "Forbidden claim",
            "resume",
        ));
        let original_versions = LearningRepo::history(db.pool(), &profile.id.to_string())
            .await
            .unwrap()
            .len();
        assert!(ProfileRepo::save_with_evidence(db.pool(), &next)
            .await
            .is_err());
        let stored = ProfileRepo::load(db.pool()).await.unwrap().unwrap();
        assert_eq!(stored.name, "Ada");
        assert_eq!(stored.skills, vec!["Rust"]);
        assert!(stored
            .evidence_bank
            .entries
            .iter()
            .any(|e| e.claim.contains("Rust")));
        assert!(!stored
            .evidence_bank
            .entries
            .iter()
            .any(|e| e.claim.contains("Go")));
        assert_eq!(
            LearningRepo::history(db.pool(), &profile.id.to_string())
                .await
                .unwrap()
                .len(),
            original_versions
        );
        next.evidence_bank
            .entries
            .retain(|e| e.claim != "Forbidden claim");
        ProfileRepo::save_with_evidence(db.pool(), &next)
            .await
            .unwrap();
        let stored = ProfileRepo::load(db.pool()).await.unwrap().unwrap();
        assert_eq!(stored.name, "Changed name");
        assert_eq!(stored.skills, vec!["Go"]);
        assert!(stored
            .evidence_bank
            .entries
            .iter()
            .any(|e| e.source == "github:ada:commit:1"));
        assert!(!stored
            .evidence_bank
            .entries
            .iter()
            .any(|e| e.claim.contains("Rust")));
        let other = UserProfile::new("Different person", "different@example.com");
        ProfileRepo::save_with_evidence(db.pool(), &other)
            .await
            .unwrap();
        assert!(ProfileRepo::load(db.pool())
            .await
            .unwrap()
            .unwrap()
            .evidence_bank
            .entries
            .is_empty());
    }
}
