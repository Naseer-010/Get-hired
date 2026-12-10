use chrono::{DateTime, Utc};
use sqlx::{Pool, Sqlite};

use crate::error::StoreError;
use crate::models::DossierRow;
use get_hired_core::types::{Dossier, Id};

pub struct DossierRepo;

impl DossierRepo {
    /// Save or replace a company dossier for an opportunity.
    pub async fn save(pool: &Pool<Sqlite>, dossier: &Dossier) -> Result<(), StoreError> {
        let founder_bios = serde_json::to_string(&dossier.founder_bios)?;
        let recent_news = serde_json::to_string(&dossier.recent_news)?;
        let tech_stack = serde_json::to_string(&dossier.tech_stack)?;
        let raw_sources = serde_json::to_string(&dossier.raw_sources)?;

        sqlx::query(
            r#"INSERT OR REPLACE INTO dossiers
            (opportunity_id, company_summary, founder_bios, recent_news, tech_stack, hook, raw_sources, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"#,
        )
        .bind(dossier.opportunity_id.to_string())
        .bind(&dossier.company_summary)
        .bind(&founder_bios)
        .bind(&recent_news)
        .bind(&tech_stack)
        .bind(&dossier.hook)
        .bind(&raw_sources)
        .bind(dossier.created_at.to_rfc3339())
        .execute(pool)
        .await?;

        Ok(())
    }

    /// Fetch the dossier for a given opportunity ID.
    pub async fn get_by_opportunity(
        pool: &Pool<Sqlite>,
        opportunity_id: &str,
    ) -> Result<Option<Dossier>, StoreError> {
        let row =
            sqlx::query_as::<_, DossierRow>("SELECT * FROM dossiers WHERE opportunity_id = ?1")
                .bind(opportunity_id)
                .fetch_optional(pool)
                .await?;

        row.map(|r| row_to_domain(&r)).transpose()
    }
}

fn row_to_domain(row: &DossierRow) -> Result<Dossier, StoreError> {
    let opp_uuid = uuid::Uuid::parse_str(&row.opportunity_id)
        .map(Id)
        .unwrap_or_else(|_| Id::new());
    let founder_bios: Vec<String> = row
        .founder_bios
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let recent_news: Vec<String> = row
        .recent_news
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let tech_stack: Vec<String> = row
        .tech_stack
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let raw_sources: Vec<String> = row
        .raw_sources
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let created_at = DateTime::parse_from_rfc3339(&row.created_at)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    Ok(Dossier {
        opportunity_id: opp_uuid,
        company_summary: row.company_summary.clone(),
        founder_bios,
        recent_news,
        tech_stack,
        hook: row.hook.clone(),
        raw_sources,
        created_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::OpportunityRepo;
    use crate::Database;
    use get_hired_core::types::{Opportunity, SourceKind};

    #[tokio::test]
    async fn test_dossier_save_and_load() {
        let db = Database::in_memory().await.unwrap();
        let opp = Opportunity::new("Founding Engineer", "CoolAI", SourceKind::YcDirectory);
        OpportunityRepo::insert(db.pool(), &opp).await.unwrap();

        let dossier = Dossier {
            opportunity_id: opp.id,
            company_summary: Some("Builds fast inference runtimes.".to_string()),
            founder_bios: vec!["Jane Doe (ex-Google Brain)".to_string()],
            recent_news: vec!["Launched v0.2 open-source engine".to_string()],
            tech_stack: vec!["Rust".to_string(), "CUDA".to_string()],
            hook: Some("Saw your v0.2 kernel benchmark post on HN".to_string()),
            raw_sources: vec!["https://coolai.dev".to_string()],
            created_at: Utc::now(),
        };

        DossierRepo::save(db.pool(), &dossier).await.unwrap();
        let loaded = DossierRepo::get_by_opportunity(db.pool(), &opp.id.to_string())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            loaded.hook.as_deref(),
            Some("Saw your v0.2 kernel benchmark post on HN")
        );
        assert_eq!(loaded.tech_stack, vec!["Rust", "CUDA"]);

        db.close().await;
    }
}
