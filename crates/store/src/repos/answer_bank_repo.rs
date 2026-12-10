use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::AnswerBankRow;

pub struct AnswerBankRepo;

impl AnswerBankRepo {
    /// Save or update an answer bank entry.
    pub async fn upsert(
        pool: &Pool<Sqlite>,
        id: &str,
        question_pattern: &str,
        answer: &str,
        is_sensitive: bool,
    ) -> Result<(), StoreError> {
        sqlx::query(
            r#"INSERT OR REPLACE INTO answer_bank (id, question_pattern, answer, is_sensitive)
            VALUES (?1, ?2, ?3, ?4)"#,
        )
        .bind(id)
        .bind(question_pattern)
        .bind(answer)
        .bind(is_sensitive)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// List all saved answers.
    pub async fn all(pool: &Pool<Sqlite>) -> Result<Vec<AnswerBankRow>, StoreError> {
        let rows = sqlx::query_as::<_, AnswerBankRow>(
            "SELECT * FROM answer_bank ORDER BY created_at DESC",
        )
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// Find answers whose pattern matches a question (case-insensitive substring match).
    pub async fn find_matching(
        pool: &Pool<Sqlite>,
        question: &str,
    ) -> Result<Vec<AnswerBankRow>, StoreError> {
        let all_rows = Self::all(pool).await?;
        let q_lower = question.to_lowercase();
        Ok(all_rows
            .into_iter()
            .filter(|r| {
                let pat = r.question_pattern.to_lowercase();
                q_lower.contains(&pat) || pat.contains(&q_lower)
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    #[tokio::test]
    async fn test_answer_bank_roundtrip() {
        let db = Database::in_memory().await.unwrap();
        AnswerBankRepo::upsert(
            db.pool(),
            "ans-1",
            "work authorization",
            "Yes, authorized",
            true,
        )
        .await
        .unwrap();

        let matches =
            AnswerBankRepo::find_matching(db.pool(), "Do you require work authorization?")
                .await
                .unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].answer, "Yes, authorized");
        assert!(matches[0].is_sensitive);

        db.close().await;
    }
}
