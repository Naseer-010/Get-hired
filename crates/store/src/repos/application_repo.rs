use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::ApplicationRow;
use get_hired_core::types::{Application, ApplicationStatus, Id, SourceKind};

pub struct ApplicationRepo;

impl ApplicationRepo {
    /// Insert or replace an application record.
    pub async fn save(pool: &Pool<Sqlite>, app: &Application) -> Result<(), StoreError> {
        let form_data = app.form_data.as_ref().map(|v| v.to_string());
        let submitted_at = app.submitted_at.map(|dt| dt.to_rfc3339());

        sqlx::query(
            r#"INSERT OR REPLACE INTO applications
            (id, opportunity_id, platform, status, form_data, screenshot_path, submitted_at, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"#,
        )
        .bind(app.id.to_string())
        .bind(app.opportunity_id.to_string())
        .bind(app.platform.as_str())
        .bind(app.status.as_str())
        .bind(&form_data)
        .bind(&app.screenshot_path)
        .bind(&submitted_at)
        .bind(app.created_at.to_rfc3339())
        .execute(pool)
        .await?;

        Ok(())
    }

    /// Fetch a single application by ID.
    pub async fn get_by_id(pool: &Pool<Sqlite>, id: &str) -> Result<Application, StoreError> {
        let row = sqlx::query_as::<_, ApplicationRow>("SELECT * FROM applications WHERE id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| StoreError::NotFound(format!("Application {} not found", id)))?;
        Self::row_to_domain(&row)
    }

    /// Fetch applications linked to an opportunity.
    pub async fn for_opportunity(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
    ) -> Result<Vec<Application>, StoreError> {
        let rows = sqlx::query_as::<_, ApplicationRow>(
            "SELECT * FROM applications WHERE opportunity_id = ?1 ORDER BY rowid DESC",
        )
        .bind(opportunity_id)
        .fetch_all(pool)
        .await?;
        rows.iter().map(Self::row_to_domain).collect()
    }

    /// List recent applications.
    pub async fn recent(
        pool: &Pool<Sqlite>,
        limit: i64,
    ) -> Result<Vec<ApplicationRow>, StoreError> {
        let rows = sqlx::query_as::<_, ApplicationRow>(
            "SELECT * FROM applications ORDER BY rowid DESC LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    /// List applications matching a status.
    pub async fn by_status(
        pool: &Pool<Sqlite>,
        status: ApplicationStatus,
        limit: i64,
    ) -> Result<Vec<Application>, StoreError> {
        let rows = sqlx::query_as::<_, ApplicationRow>(
            "SELECT * FROM applications WHERE status = ?1 ORDER BY rowid ASC LIMIT ?2",
        )
        .bind(status.as_str())
        .bind(limit)
        .fetch_all(pool)
        .await?;
        rows.iter().map(Self::row_to_domain).collect()
    }

    /// Pending approval cards not yet delivered in this execution mode.
    pub async fn unnotified(
        pool: &Pool<Sqlite>,
        status: ApplicationStatus,
        dry_run: bool,
        limit: i64,
    ) -> Result<Vec<Application>, StoreError> {
        let rows=sqlx::query_as::<_,ApplicationRow>("SELECT a.* FROM applications a WHERE a.status=? AND NOT EXISTS(SELECT 1 FROM monitor_state m WHERE m.key='notified:a:'||a.id||':'||?) ORDER BY a.rowid ASC LIMIT ?")
            .bind(status.as_str()).bind(dry_run.to_string()).bind(limit).fetch_all(pool).await?;
        rows.iter().map(Self::row_to_domain).collect()
    }

    /// Retry only undelivered question/CAPTCHA/attention alerts before applying the batch limit.
    pub async fn attention_queue(
        pool: &Pool<Sqlite>,
        status: ApplicationStatus,
        limit: i64,
    ) -> Result<Vec<Application>, StoreError> {
        let rows=sqlx::query_as::<_,ApplicationRow>("WITH paused AS (SELECT a.*,CASE WHEN json_type(CASE WHEN json_valid(a.form_data) THEN a.form_data ELSE '{}' END,'$.__pending_question')='text' THEN 'question:'||a.id||':'||json_extract(a.form_data,'$.__pending_question') WHEN json_extract(CASE WHEN json_valid(a.form_data) THEN a.form_data ELSE '{}' END,'$.__captcha')=1 THEN 'captcha:'||a.id ELSE 'attention:'||a.id||':'||a.status END AS notification_key FROM applications a WHERE a.status=?) SELECT a.* FROM paused a WHERE NOT EXISTS(SELECT 1 FROM monitor_state m WHERE m.key=a.notification_key) ORDER BY a.created_at ASC LIMIT ?")
            .bind(status.as_str()).bind(limit).fetch_all(pool).await?;
        rows.iter().map(Self::row_to_domain).collect()
    }

    /// Update an application's status and optional submitted timestamp.
    pub async fn update_status(
        pool: &Pool<Sqlite>,
        id: &str,
        status: ApplicationStatus,
        submitted_at: Option<&str>,
    ) -> Result<(), StoreError> {
        let res = sqlx::query(
            "UPDATE applications SET status = ?1, submitted_at = COALESCE(?2, submitted_at) WHERE id = ?3",
        )
        .bind(status.as_str())
        .bind(submitted_at)
        .bind(id)
        .execute(pool)
        .await?;

        if res.rows_affected() == 0 {
            return Err(StoreError::NotFound(format!(
                "Application {} not found",
                id
            )));
        }
        Ok(())
    }

    /// Update form_data, screenshot_path, and status after form filling.
    pub async fn update_filled(
        pool: &Pool<Sqlite>,
        id: &str,
        form_data: Option<&Value>,
        screenshot_path: Option<&str>,
        status: ApplicationStatus,
    ) -> Result<(), StoreError> {
        let form_str = form_data.map(|v| v.to_string());
        let res = sqlx::query(
            "UPDATE applications SET form_data = ?1, screenshot_path = COALESCE(?2, screenshot_path), status = ?3 WHERE id = ?4",
        )
        .bind(&form_str)
        .bind(screenshot_path)
        .bind(status.as_str())
        .bind(id)
        .execute(pool)
        .await?;

        if res.rows_affected() == 0 {
            return Err(StoreError::NotFound(format!(
                "Application {} not found",
                id
            )));
        }
        Ok(())
    }

    pub fn row_to_domain(row: &ApplicationRow) -> Result<Application, StoreError> {
        let id = uuid::Uuid::parse_str(&row.id)
            .map(Id)
            .unwrap_or_else(|_| Id::new());
        let opportunity_id = uuid::Uuid::parse_str(&row.opportunity_id)
            .map(Id)
            .unwrap_or_else(|_| Id::new());
        let platform = match row.platform.trim_matches('"') {
            "greenhouse" => SourceKind::Greenhouse,
            "lever" => SourceKind::Lever,
            "ashby" => SourceKind::Ashby,
            "workable" => SourceKind::Workable,
            "yc_directory" => SourceKind::YcDirectory,
            "hacker_news" => SourceKind::HackerNews,
            other => SourceKind::Custom(other.to_string()),
        };
        let status = match row.status.trim_matches('"') {
            "filling" => ApplicationStatus::Filling,
            "pending_approval" => ApplicationStatus::PendingApproval,
            "approved" => ApplicationStatus::Approved,
            "submitted" => ApplicationStatus::Submitted,
            "failed" => ApplicationStatus::Failed,
            "skipped" => ApplicationStatus::Skipped,
            _ => ApplicationStatus::Filling,
        };
        let form_data: Option<Value> = row
            .form_data
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?;
        let submitted_at = row
            .submitted_at
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc));
        let created_at = DateTime::parse_from_rfc3339(&row.created_at)
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());

        Ok(Application {
            id,
            opportunity_id,
            platform,
            status,
            form_data,
            screenshot_path: row.screenshot_path.clone(),
            submitted_at,
            created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::OpportunityRepo;
    use crate::Database;
    use get_hired_core::types::Opportunity;

    #[tokio::test]
    async fn test_application_save_fill_and_submit() {
        let db = Database::in_memory().await.unwrap();
        let opp = Opportunity::new("Backend Engineer", "Stripe", SourceKind::Greenhouse);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();

        let app = Application {
            id: Id::new(),
            opportunity_id: opp.id,
            platform: SourceKind::Greenhouse,
            status: ApplicationStatus::Filling,
            form_data: None,
            screenshot_path: None,
            submitted_at: None,
            created_at: Utc::now(),
        };
        let app_id = app.id.to_string();
        ApplicationRepo::save(db.pool(), &app).await.unwrap();

        let form_json = serde_json::json!({"first_name": "Ada", "email": "ada@example.com"});
        ApplicationRepo::update_filled(
            db.pool(),
            &app_id,
            Some(&form_json),
            Some("screenshots/app.png"),
            ApplicationStatus::PendingApproval,
        )
        .await
        .unwrap();

        let pending = ApplicationRepo::by_status(db.pool(), ApplicationStatus::PendingApproval, 10)
            .await
            .unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(
            pending[0].screenshot_path.as_deref(),
            Some("screenshots/app.png")
        );

        let now = Utc::now().to_rfc3339();
        ApplicationRepo::update_status(
            db.pool(),
            &app_id,
            ApplicationStatus::Submitted,
            Some(&now),
        )
        .await
        .unwrap();
        let loaded = ApplicationRepo::get_by_id(db.pool(), &app_id)
            .await
            .unwrap();
        assert_eq!(loaded.status, ApplicationStatus::Submitted);
        assert!(loaded.submitted_at.is_some());

        db.close().await;
    }
}
