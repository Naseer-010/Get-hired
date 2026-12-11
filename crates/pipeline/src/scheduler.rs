//! Cron scheduler built on `tokio-cron-scheduler` for automated discovery,
//! reply tracking / follow-ups, and daily Telegram digests.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio_cron_scheduler::{Job, JobScheduler};
use tracing::{error, info};

use crate::engine::{Pipeline, RunOptions};

/// Cron expressions (6-field seconds-first format required by `tokio-cron-scheduler`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduleConfig {
    /// Cron expression for discovery + scoring + research + drafting passes (e.g., every 6 hours)
    pub discover_cron: String,
    /// Cron expression for reply checks and due follow-up preparation (e.g., hourly)
    pub track_cron: String,
    /// Cron expression for daily Telegram digest delivery (e.g., 09:00 UTC)
    pub digest_cron: String,
    /// Maximum opportunities fetched per source on scheduled runs
    pub max_per_source: usize,
    /// Maximum opportunities included in each daily digest
    pub digest_limit: usize,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self {
            discover_cron: "0 0 */6 * * *".to_string(),
            track_cron: "0 0 * * * *".to_string(),
            digest_cron: "0 0 9 * * *".to_string(),
            max_per_source: 30,
            digest_limit: 10,
        }
    }
}

impl ScheduleConfig {
    /// Validate all expressions without starting any jobs or making network requests.
    pub fn validate(&self) -> anyhow::Result<()> {
        for expression in [&self.discover_cron, &self.track_cron, &self.digest_cron] {
            let _ = Job::new_async(expression.as_str(), |_, _| Box::pin(async {}))?;
        }
        Ok(())
    }
}

/// Start the cron scheduler for periodic discovery/drafting, reply tracking, and daily digests.
pub async fn start_scheduler(
    pipeline: Arc<Pipeline>,
    cfg: &ScheduleConfig,
) -> anyhow::Result<JobScheduler> {
    let sched = JobScheduler::new().await?;

    let p_discover = pipeline.clone();
    let max_per_source = cfg.max_per_source;
    let discover_job = Job::new_async(cfg.discover_cron.as_str(), move |_uuid, _lock| {
        let p = p_discover.clone();
        Box::pin(async move {
            info!("Scheduled discovery/score/research/draft tick triggered");
            let opts = RunOptions {
                run_discover: true,
                run_score: true,
                run_research: true,
                run_draft: true,
                run_apply: true,
                run_track: false,
                send_digest: false,
                limit: max_per_source,
                ..Default::default()
            };
            if let Err(e) = p.run_once(&opts).await {
                error!(error = %e, "Scheduled discovery pass failed");
            }
        })
    })?;
    sched.add(discover_job).await?;

    let p_track = pipeline.clone();
    let track_job = Job::new_async(cfg.track_cron.as_str(), move |_uuid, _lock| {
        let p = p_track.clone();
        Box::pin(async move {
            info!("Scheduled reply-tracking & follow-up tick triggered");
            let opts = RunOptions {
                run_discover: false,
                run_score: false,
                run_research: false,
                run_draft: false,
                run_track: true,
                send_digest: false,
                ..Default::default()
            };
            if let Err(e) = p.run_once(&opts).await {
                error!(error = %e, "Scheduled reply-tracking pass failed");
            }
        })
    })?;
    sched.add(track_job).await?;

    let p_digest = pipeline;
    let digest_limit = cfg.digest_limit;
    let digest_job = Job::new_async(cfg.digest_cron.as_str(), move |_uuid, _lock| {
        let p = p_digest.clone();
        Box::pin(async move {
            info!("Scheduled daily digest tick triggered");
            let opts = RunOptions {
                run_discover: false,
                run_score: false,
                run_research: false,
                run_draft: false,
                run_track: false,
                send_digest: true,
                digest_limit,
                ..Default::default()
            };
            if let Err(e) = p.run_once(&opts).await {
                error!(error = %e, "Scheduled daily digest failed");
            }
        })
    })?;
    sched.add(digest_job).await?;

    sched.start().await?;
    info!(
        discover = %cfg.discover_cron,
        track = %cfg.track_cron,
        digest = %cfg.digest_cron,
        "Pipeline cron scheduler started"
    );
    Ok(sched)
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_llm::faux::FauxProvider;
    use get_hired_outreach::{DossierResearcher, HookRegistry, OpportunityScorer};
    use get_hired_store::Database;

    #[tokio::test]
    async fn test_scheduler_starts_and_shuts_down() {
        let db = Database::in_memory().await.unwrap();
        let llm = Arc::new(FauxProvider::new());
        let pipeline = Arc::new(Pipeline::new(
            db.clone(),
            vec![],
            OpportunityScorer::new(llm.clone()),
            DossierResearcher::offline(llm).unwrap(),
            HookRegistry::new(),
            None,
            true,
        ));

        let mut sched = start_scheduler(pipeline, &ScheduleConfig::default())
            .await
            .unwrap();
        sched.shutdown().await.unwrap();
        db.close().await;
    }
}
