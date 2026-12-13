use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::EvidenceRow;
use get_hired_core::evidence::{Evidence, EvidenceBank, EvidenceCategory};
use get_hired_core::types::Id;

pub struct EvidenceRepo;

impl EvidenceRepo {
    /// Encode a `Vec<f64>` embedding vector into little-endian bytes for SQLite BLOB storage.
    pub fn encode_embedding(embedding: &[f64]) -> Vec<u8> {
        embedding.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    /// Decode little-endian SQLite BLOB bytes back into `Vec<f64>`.
    pub fn decode_embedding(bytes: &[u8]) -> Option<Vec<f64>> {
        if bytes.is_empty() || !bytes.len().is_multiple_of(8) {
            return None;
        }
        let (chunks, _) = bytes.as_chunks::<8>();
        Some(chunks.iter().map(|c| f64::from_le_bytes(*c)).collect())
    }

    /// Insert a new evidence entry.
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
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)"#,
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

    /// Persist an entire [`EvidenceBank`] (replacing prior entries).
    pub async fn replace_bank(pool: &Pool<Sqlite>, bank: &EvidenceBank) -> Result<(), StoreError> {
        Self::clear(pool).await?;
        for ev in &bank.entries {
            let category = ev.category.as_str();
            let emb_bytes = ev.embedding.as_deref().map(Self::encode_embedding);
            Self::insert(
                pool,
                &ev.id.to_string(),
                &category,
                &ev.claim,
                &ev.source,
                ev.details.as_deref(),
                emb_bytes.as_deref(),
            )
            .await?;
        }
        Ok(())
    }

    /// Load all persisted evidence rows into an in-memory [`EvidenceBank`].
    pub async fn load_bank(pool: &Pool<Sqlite>) -> Result<EvidenceBank, StoreError> {
        Ok(Self::bank_from_rows(Self::all(pool).await?))
    }

    /// Reuse evidence decoding when callers require a shared SQLite read snapshot.
    pub(crate) fn bank_from_rows(rows: Vec<EvidenceRow>) -> EvidenceBank {
        let mut bank = EvidenceBank::new();
        for row in rows {
            let id = uuid::Uuid::parse_str(&row.id)
                .map(Id)
                .unwrap_or_else(|_| Id::new());
            let category = parse_category(&row.category);
            let mut ev = Evidence::new(category, row.claim, row.source);
            ev.id = id;
            if let Some(details) = row.details {
                ev = ev.with_details(details);
            }
            if let Some(bytes) = row.embedding.as_deref().and_then(Self::decode_embedding) {
                ev = ev.with_embedding(bytes);
            }
            bank.add(ev);
        }
        bank
    }

    /// Get all evidence entries.
    pub async fn all(pool: &Pool<Sqlite>) -> Result<Vec<EvidenceRow>, StoreError> {
        let rows =
            sqlx::query_as::<_, EvidenceRow>("SELECT * FROM evidence ORDER BY created_at DESC")
                .fetch_all(pool)
                .await?;
        Ok(rows)
    }

    /// Get evidence by category.
    pub async fn by_category(
        pool: &Pool<Sqlite>,
        category: &str,
    ) -> Result<Vec<EvidenceRow>, StoreError> {
        let rows = sqlx::query_as::<_, EvidenceRow>("SELECT * FROM evidence WHERE category = ?1")
            .bind(category)
            .fetch_all(pool)
            .await?;
        Ok(rows)
    }

    /// Search evidence by keyword in claim or details.
    pub async fn search(
        pool: &Pool<Sqlite>,
        keyword: &str,
    ) -> Result<Vec<EvidenceRow>, StoreError> {
        let pattern = format!("%{}%", keyword);
        let rows = sqlx::query_as::<_, EvidenceRow>(
            "SELECT * FROM evidence WHERE claim LIKE ?1 OR details LIKE ?1",
        )
        .bind(&pattern)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Delete all evidence (for re-ingestion).
    pub async fn clear(pool: &Pool<Sqlite>) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM evidence").execute(pool).await?;
        Ok(())
    }
}

fn parse_category(s: &str) -> EvidenceCategory {
    let trimmed = s.trim_matches('"');
    match trimmed {
        "project" => EvidenceCategory::Project,
        "experience" => EvidenceCategory::Experience,
        "skill" => EvidenceCategory::Skill,
        "education" => EvidenceCategory::Education,
        "achievement" => EvidenceCategory::Achievement,
        "credential" => EvidenceCategory::Credential,
        "leadership" => EvidenceCategory::Leadership,
        "open_source" => EvidenceCategory::OpenSource,
        "publication" => EvidenceCategory::Publication,
        other => {
            EvidenceCategory::Custom(other.strip_prefix("custom:").unwrap_or(other).to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    #[tokio::test]
    async fn compatibility_migration_reclassifies_bullets_without_replacing_evidence_ids() {
        let db = Database::in_memory().await.unwrap();
        for (id, source, details) in [
            ("role-id", "resume:Lab", Some("Role: Engineer at Lab")),
            ("project-id", "project:Compiler", Some("Project: Compiler")),
            ("award-id", "resume", None),
        ] {
            EvidenceRepo::insert(db.pool(), id, "achievement", id, source, details, None)
                .await
                .unwrap();
        }
        sqlx::raw_sql(include_str!(
            "../../migrations/006_resume_evidence_categories.sql"
        ))
        .execute(db.pool())
        .await
        .unwrap();
        let entries: Vec<(String, String)> =
            sqlx::query_as("SELECT id, category FROM evidence ORDER BY id")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(
            entries,
            vec![
                ("award-id".to_owned(), "achievement".to_owned()),
                ("project-id".to_owned(), "project".to_owned()),
                ("role-id".to_owned(), "experience".to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn test_evidence_bank_persistence_and_embeddings() {
        let db = Database::in_memory().await.unwrap();
        let mut bank = EvidenceBank::new();
        bank.add(
            Evidence::new(
                EvidenceCategory::Project,
                "Built get-hired harness",
                "github",
            )
            .with_details("Async Rust + SQLite")
            .with_embedding(vec![0.5, 0.5, 0.707]),
        );

        EvidenceRepo::replace_bank(db.pool(), &bank).await.unwrap();

        let rows = EvidenceRepo::by_category(db.pool(), "project")
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);

        let hits = EvidenceRepo::search(db.pool(), "SQLite").await.unwrap();
        assert_eq!(hits.len(), 1);

        let loaded = EvidenceRepo::load_bank(db.pool()).await.unwrap();
        assert_eq!(loaded.entries.len(), 1);
        let emb = loaded.entries[0].embedding.as_ref().unwrap();
        assert_eq!(emb.len(), 3);
        assert!((emb[2] - 0.707).abs() < 1e-6);

        db.close().await;
    }
}
