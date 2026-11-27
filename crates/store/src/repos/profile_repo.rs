use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::UserProfileRow;
use get_hired_core::profile::UserProfile;

pub struct ProfileRepo;

impl ProfileRepo {
    /// Save or update the user profile
    pub async fn save(
        pool: &Pool<Sqlite>,
        profile: &UserProfile,
    ) -> Result<(), StoreError> {
        let data = serde_json::to_string(profile)?;
        sqlx::query(
            r#"INSERT OR REPLACE INTO user_profile (id, data, updated_at)
            VALUES (?1, ?2, datetime('now'))"#
        )
        .bind(profile.id.to_string())
        .bind(&data)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Load the user profile (there should be at most one)
    pub async fn load(pool: &Pool<Sqlite>) -> Result<Option<UserProfile>, StoreError> {
        let row = sqlx::query_as::<_, UserProfileRow>(
            "SELECT * FROM user_profile LIMIT 1"
        )
        .fetch_optional(pool)
        .await?;

        match row {
            Some(r) => {
                let profile: UserProfile = serde_json::from_str(&r.data)?;
                Ok(Some(profile))
            }
            None => Ok(None),
        }
    }

    /// Delete the user profile
    pub async fn delete(pool: &Pool<Sqlite>) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM user_profile").execute(pool).await?;
        Ok(())
    }
}
