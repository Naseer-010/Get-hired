use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::UserProfileRow;
use crate::repos::EvidenceRepo;
use get_hired_core::profile::UserProfile;

pub struct ProfileRepo;

impl ProfileRepo {
    /// Save or update the user profile (replacing any previous singleton profile).
    pub async fn save(pool: &Pool<Sqlite>, profile: &UserProfile) -> Result<(), StoreError> {
        let data = serde_json::to_string(profile)?;
        sqlx::query("DELETE FROM user_profile")
            .execute(pool)
            .await?;
        sqlx::query(
            r#"INSERT INTO user_profile (id, data, updated_at)
            VALUES (?1, ?2, datetime('now'))"#,
        )
        .bind(profile.id.to_string())
        .bind(&data)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Load the user profile along with its persisted evidence bank.
    pub async fn load(pool: &Pool<Sqlite>) -> Result<Option<UserProfile>, StoreError> {
        let row = sqlx::query_as::<_, UserProfileRow>("SELECT * FROM user_profile LIMIT 1")
            .fetch_optional(pool)
            .await?;

        match row {
            Some(r) => {
                let mut profile: UserProfile = serde_json::from_str(&r.data)?;
                profile.evidence_bank = EvidenceRepo::load_bank(pool).await?;
                Ok(Some(profile))
            }
            None => Ok(None),
        }
    }

    /// Delete the user profile.
    pub async fn delete(pool: &Pool<Sqlite>) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM user_profile").execute(pool).await?;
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
