use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteJournalMode, SqliteSynchronous};
use sqlx::{Pool, Sqlite};
use std::path::Path;
use tracing::info;

use crate::error::StoreError;

/// Main database handle
#[derive(Clone)]
pub struct Database {
    pool: Pool<Sqlite>,
}

impl Database {
    /// Create a new database connection, running migrations if needed
    pub async fn new(path: &str) -> Result<Self, StoreError> {
        let path = if path == ":memory:" {
            path.to_string()
        } else {
            // Ensure parent directory exists
            if let Some(parent) = Path::new(path).parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    StoreError::Database(sqlx::Error::Configuration(
                        format!("Failed to create database directory: {}", e).into()
                    ))
                })?;
            }
            path.to_string()
        };

        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true);

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await?;

        info!("Connected to SQLite database at {}", path);

        let db = Self { pool };
        db.run_migrations().await?;

        Ok(db)
    }

    /// Create an in-memory database (for testing)
    pub async fn in_memory() -> Result<Self, StoreError> {
        Self::new(":memory:").await
    }

    /// Run database migrations
    async fn run_migrations(&self) -> Result<(), StoreError> {
        // Run the initial schema
        let migration_sql = include_str!("../migrations/001_initial.sql");

        sqlx::raw_sql(migration_sql)
            .execute(&self.pool)
            .await?;

        info!("Database migrations complete");
        Ok(())
    }

    /// Get a reference to the connection pool
    pub fn pool(&self) -> &Pool<Sqlite> {
        &self.pool
    }

    /// Close the database connection pool
    pub async fn close(&self) {
        self.pool.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_create_in_memory_database() {
        let db = Database::in_memory().await.unwrap();

        // Verify tables exist
        let result = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='opportunities'"
        )
        .fetch_one(db.pool())
        .await
        .unwrap();

        assert_eq!(result, 1);
        db.close().await;
    }

    #[tokio::test]
    async fn test_all_tables_created() {
        let db = Database::in_memory().await.unwrap();

        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name"
        )
        .fetch_all(db.pool())
        .await
        .unwrap();

        let expected = vec![
            "answer_bank", "applications", "audit_log", "contacts",
            "daily_stats", "dossiers", "drafts", "evidence",
            "followups", "opportunities", "opportunity_contacts",
            "pipeline_state", "user_profile",
        ];

        for table_name in &expected {
            assert!(tables.contains(&table_name.to_string()), "Missing table: {}", table_name);
        }

        db.close().await;
    }
}
