use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::EvidenceRow;

pub struct EvidenceRepo;

impl EvidenceRepo {
    /// Insert a new evidence entry
    pub async fn insert(
        pool: &Pool<Sqlite>,
        id: &str,
        category: &str,
        claim: &str,
        source: &str,
        details: Option<&str>,
        embedding: Option<&[u8]>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            r#"INSERT INTO evidence (id, category, claim, source, details, embedding)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)"#
        )
        .bind(id)
        .bind(category)
        .bind(claim)
        .bind(source)
        .bind(details)
        .bind(embedding)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Get all evidence entries
    pub async fn all(pool: &Pool<Sqlite>) -> Result<Vec<EvidenceRow>, StoreError> {
        let rows = sqlx::query_as::<_, EvidenceRow>(
            "SELECT * FROM evidence ORDER BY created_at DESC"
        )
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Get evidence by category
    pub async fn by_category(
        pool: &Pool<Sqlite>,
        category: &str,
    ) -> Result<Vec<EvidenceRow>, StoreError> {
        let rows = sqlx::query_as::<_, EvidenceRow>(
            "SELECT * FROM evidence WHERE category = ?1"
        )
        .bind(category)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Search evidence by keyword in claim
    pub async fn search(
        pool: &Pool<Sqlite>,
        keyword: &str,
    ) -> Result<Vec<EvidenceRow>, StoreError> {
        let pattern = format!("%{}%", keyword);
        let rows = sqlx::query_as::<_, EvidenceRow>(
            "SELECT * FROM evidence WHERE claim LIKE ?1 OR details LIKE ?1"
        )
        .bind(&pattern)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Delete all evidence (for re-ingestion)
    pub async fn clear(pool: &Pool<Sqlite>) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM evidence").execute(pool).await?;
        Ok(())
    }
}
