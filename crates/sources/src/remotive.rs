//! Remotive's public remote-jobs API. Attribution URLs are retained on every record.
use crate::{build_http_client, html_to_text, matches_filters};
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use get_hired_core::{
    traits::{Source, SourceContext},
    types::{Opportunity, SourceKind},
};
use serde::Deserialize;

pub struct RemotiveSource {
    client: reqwest::Client,
}
impl RemotiveSource {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            client: build_http_client()?,
        })
    }
    pub fn parse_jobs(body: &str, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        #[derive(Deserialize)]
        struct Feed {
            jobs: Vec<Job>,
        }
        #[derive(Deserialize)]
        struct Job {
            id: u64,
            title: String,
            company_name: String,
            url: String,
            description: String,
            #[serde(default)]
            candidate_required_location: String,
            #[serde(default)]
            publication_date: String,
            #[serde(default)]
            tags: Vec<String>,
            #[serde(default)]
            category: String,
        }
        if ctx.max_results == 0 {
            return Ok(Vec::new());
        }
        let feed: Feed = serde_json::from_str(body)?;
        Ok(feed
            .jobs
            .into_iter()
            .filter_map(|job| {
                let description = html_to_text(&job.description);
                if !matches_filters(
                    &format!(
                        "{} {} {} {}",
                        job.title,
                        job.company_name,
                        description,
                        job.tags.join(" ")
                    ),
                    &ctx.filters,
                ) {
                    return None;
                }
                // Keep the originating Remotive listing URL rather than replacing it with employer links.
                let mut opp = Opportunity::new(
                    job.title,
                    job.company_name,
                    SourceKind::Custom("remotive".into()),
                );
                opp.source_id = Some(job.id.to_string());
                opp.url = Some(job.url);
                opp.description = Some(description);
                opp.remote = Some(true);
                opp.location = (!job.candidate_required_location.is_empty())
                    .then_some(job.candidate_required_location);
                opp.tags = job.tags;
                if !job.category.is_empty() {
                    opp.tags.push(job.category);
                }
                opp.tags.push("Remotive".into());
                let published = DateTime::parse_from_rfc3339(&job.publication_date)
                    .map(|t| t.with_timezone(&Utc))
                    .ok()
                    .or_else(|| {
                        NaiveDateTime::parse_from_str(&job.publication_date, "%Y-%m-%dT%H:%M:%S")
                            .ok()
                            .map(|t| t.and_utc())
                    });
                if let Some(time) = published {
                    opp.created_at = time;
                }
                Some(opp)
            })
            .take(ctx.max_results)
            .collect())
    }
    fn may_fetch(ctx: &SourceContext) -> bool {
        ctx.last_fetch
            .is_none_or(|last| Utc::now() - last >= Duration::hours(6))
    }
}
#[async_trait]
impl Source for RemotiveSource {
    fn name(&self) -> &str {
        "remotive"
    }
    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        // Remotive recommends at most four fetches per day. Durable source checkpoints
        // supplied by the pipeline preserve this bound across process restarts.
        if !Self::may_fetch(ctx) || ctx.max_results == 0 {
            return Ok(Vec::new());
        }
        let body = self
            .client
            .get("https://remotive.com/api/remote-jobs")
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        Self::parse_jobs(&body, ctx)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_remote_jobs_retaining_attribution_and_publication_time() {
        let jobs=RemotiveSource::parse_jobs(r#"{"jobs":[{"id":42,"title":"Rust backend engineer","company_name":"Acme","url":"https://remotive.com/remote-jobs/software-dev/rust-42","description":"<p>Build <b>Rust</b> systems</p>","candidate_required_location":"Worldwide","publication_date":"2026-12-01T08:30:00","tags":["rust"],"category":"Software Development"}]}"#,&SourceContext{filters:vec!["rust".into()],..Default::default()}).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].source_id.as_deref(), Some("42"));
        assert_eq!(jobs[0].remote, Some(true));
        assert!(jobs[0]
            .url
            .as_ref()
            .unwrap()
            .starts_with("https://remotive.com/"));
        assert_eq!(jobs[0].description.as_deref(), Some("Build Rust systems"));
        assert_eq!(jobs[0].created_at.to_rfc3339(), "2026-12-01T08:30:00+00:00");
    }
    #[test]
    fn cooldown_survives_a_recent_persisted_checkpoint() {
        assert!(!RemotiveSource::may_fetch(&SourceContext {
            last_fetch: Some(Utc::now() - Duration::hours(5)),
            ..Default::default()
        }));
        assert!(RemotiveSource::may_fetch(&SourceContext {
            last_fetch: Some(Utc::now() - Duration::hours(7)),
            ..Default::default()
        }));
    }
}
