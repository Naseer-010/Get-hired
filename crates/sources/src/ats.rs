//! Public ATS JSON job-board sources: Greenhouse, Lever, Ashby, and Workable.

use async_trait::async_trait;
use serde::Deserialize;
use tracing::{debug, instrument, warn};

use get_hired_core::traits::{Source, SourceContext};
use get_hired_core::types::{Opportunity, SourceKind};

use crate::{build_http_client, html_to_text, matches_filters};

// ---------------------------------------------------------------------------
// Greenhouse
// ---------------------------------------------------------------------------

/// Fetches public job postings from Greenhouse (`boards-api.greenhouse.io`).
pub struct GreenhouseSource {
    client: reqwest::Client,
    boards: Vec<String>,
    base_url: String,
}

impl GreenhouseSource {
    pub fn new(boards: Vec<String>) -> anyhow::Result<Self> {
        Ok(Self {
            client: build_http_client()?,
            boards,
            base_url: "https://boards-api.greenhouse.io/v1/boards".to_string(),
        })
    }

    pub fn parse_board_json(
        board: &str,
        body: &str,
        ctx: &SourceContext,
    ) -> anyhow::Result<Vec<Opportunity>> {
        let resp: GreenhouseResponse = serde_json::from_str(body)?;
        let mut opps = Vec::new();

        for job in resp.jobs {
            let description = job.content.as_deref().map(html_to_text);
            let location = job.location.and_then(|l| l.name);
            let hay = format!(
                "{} {} {}",
                job.title,
                location.as_deref().unwrap_or(""),
                description.as_deref().unwrap_or("")
            );
            if !matches_filters(&hay, &ctx.filters) {
                continue;
            }

            let mut opp = Opportunity::new(job.title, board.to_string(), SourceKind::Greenhouse);
            opp.source_id = Some(format!("gh:{}:{}", board, job.id));
            opp.url = Some(job.absolute_url);
            opp.location = location.clone();
            opp.remote = location
                .as_deref()
                .map(|l| l.to_lowercase().contains("remote"));
            opp.description = description;
            opp.tags = vec!["greenhouse".to_string(), board.to_string()];
            opps.push(opp);
            if opps.len() >= ctx.max_results {
                break;
            }
        }
        Ok(opps)
    }
}

#[derive(Debug, Deserialize)]
struct GreenhouseResponse {
    jobs: Vec<GreenhouseJob>,
}

#[derive(Debug, Deserialize)]
struct GreenhouseJob {
    id: serde_json::Value,
    title: String,
    absolute_url: String,
    #[serde(default)]
    location: Option<GreenhouseLocation>,
    #[serde(default)]
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GreenhouseLocation {
    #[serde(default)]
    name: Option<String>,
}

#[async_trait]
impl Source for GreenhouseSource {
    fn name(&self) -> &str {
        "greenhouse"
    }

    #[instrument(skip(self, ctx))]
    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        let mut all = Vec::new();
        for board in &self.boards {
            let url = format!("{}/{}/jobs?content=true", self.base_url, board);
            debug!("Fetching Greenhouse board {}", url);
            match self.client.get(&url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = resp.text().await?;
                    let mut items = Self::parse_board_json(board, &body, ctx)?;
                    all.append(&mut items);
                }
                Ok(resp) => warn!("Greenhouse board '{}' returned {}", board, resp.status()),
                Err(e) => warn!("Greenhouse board '{}' failed: {}", board, e),
            }
            if all.len() >= ctx.max_results {
                all.truncate(ctx.max_results);
                break;
            }
        }
        Ok(all)
    }
}

// ---------------------------------------------------------------------------
// Lever
// ---------------------------------------------------------------------------

/// Fetches public job postings from Lever (`api.lever.co/v0/postings/{company}`).
pub struct LeverSource {
    client: reqwest::Client,
    companies: Vec<String>,
    base_url: String,
}

impl LeverSource {
    pub fn new(companies: Vec<String>) -> anyhow::Result<Self> {
        Ok(Self {
            client: build_http_client()?,
            companies,
            base_url: "https://api.lever.co/v0/postings".to_string(),
        })
    }

    pub fn parse_postings_json(
        company: &str,
        body: &str,
        ctx: &SourceContext,
    ) -> anyhow::Result<Vec<Opportunity>> {
        let postings: Vec<LeverPosting> = serde_json::from_str(body)?;
        let mut opps = Vec::new();

        for p in postings {
            let location = p.categories.as_ref().and_then(|c| c.location.clone());
            let team = p.categories.as_ref().and_then(|c| c.team.clone());
            let description = p
                .description_plain
                .clone()
                .or_else(|| p.description.as_deref().map(html_to_text));

            let hay = format!(
                "{} {} {} {}",
                p.text,
                team.as_deref().unwrap_or(""),
                location.as_deref().unwrap_or(""),
                description.as_deref().unwrap_or("")
            );
            if !matches_filters(&hay, &ctx.filters) {
                continue;
            }

            let mut opp = Opportunity::new(p.text, company.to_string(), SourceKind::Lever);
            opp.source_id = Some(format!("lever:{}:{}", company, p.id));
            opp.url = p.hosted_url.or(p.apply_url);
            opp.location = location.clone();
            opp.remote = location
                .as_deref()
                .map(|l| l.to_lowercase().contains("remote"));
            opp.description = description;
            let mut tags = vec!["lever".to_string(), company.to_string()];
            if let Some(t) = team {
                tags.push(t);
            }
            opp.tags = tags;
            opps.push(opp);
            if opps.len() >= ctx.max_results {
                break;
            }
        }
        Ok(opps)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LeverPosting {
    id: String,
    text: String,
    #[serde(default)]
    hosted_url: Option<String>,
    #[serde(default)]
    apply_url: Option<String>,
    #[serde(default)]
    description_plain: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    categories: Option<LeverCategories>,
}

#[derive(Debug, Deserialize)]
struct LeverCategories {
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    team: Option<String>,
}

#[async_trait]
impl Source for LeverSource {
    fn name(&self) -> &str {
        "lever"
    }

    #[instrument(skip(self, ctx))]
    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        let mut all = Vec::new();
        for company in &self.companies {
            let url = format!("{}/{}?mode=json", self.base_url, company);
            debug!("Fetching Lever board {}", url);
            match self.client.get(&url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = resp.text().await?;
                    let mut items = Self::parse_postings_json(company, &body, ctx)?;
                    all.append(&mut items);
                }
                Ok(resp) => warn!("Lever board '{}' returned {}", company, resp.status()),
                Err(e) => warn!("Lever board '{}' failed: {}", company, e),
            }
            if all.len() >= ctx.max_results {
                all.truncate(ctx.max_results);
                break;
            }
        }
        Ok(all)
    }
}

// ---------------------------------------------------------------------------
// Ashby
// ---------------------------------------------------------------------------

/// Fetches public job postings from Ashby (`api.ashbyhq.com/posting-api/job-board/{board}`).
pub struct AshbySource {
    client: reqwest::Client,
    boards: Vec<String>,
    base_url: String,
}

impl AshbySource {
    pub fn new(boards: Vec<String>) -> anyhow::Result<Self> {
        Ok(Self {
            client: build_http_client()?,
            boards,
            base_url: "https://api.ashbyhq.com/posting-api/job-board".to_string(),
        })
    }

    pub fn parse_board_json(
        board: &str,
        body: &str,
        ctx: &SourceContext,
    ) -> anyhow::Result<Vec<Opportunity>> {
        let resp: AshbyResponse = serde_json::from_str(body)?;
        let mut opps = Vec::new();

        for job in resp.jobs {
            let description = job
                .description_plain
                .clone()
                .or_else(|| job.description_html.as_deref().map(html_to_text));
            let hay = format!(
                "{} {} {}",
                job.title,
                job.location.as_deref().unwrap_or(""),
                description.as_deref().unwrap_or("")
            );
            if !matches_filters(&hay, &ctx.filters) {
                continue;
            }

            let mut opp = Opportunity::new(job.title, board.to_string(), SourceKind::Ashby);
            opp.source_id = Some(format!("ashby:{}:{}", board, job.id));
            opp.url = job.job_url.or(job.apply_url);
            opp.location = job.location.clone();
            opp.remote = job.is_remote.or_else(|| {
                job.location
                    .as_deref()
                    .map(|l| l.to_lowercase().contains("remote"))
            });
            opp.description = description;
            let mut tags = vec!["ashby".to_string(), board.to_string()];
            if let Some(dept) = job.department {
                tags.push(dept);
            }
            opp.tags = tags;
            opps.push(opp);
            if opps.len() >= ctx.max_results {
                break;
            }
        }
        Ok(opps)
    }
}

#[derive(Debug, Deserialize)]
struct AshbyResponse {
    jobs: Vec<AshbyJob>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AshbyJob {
    id: String,
    title: String,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    department: Option<String>,
    #[serde(default)]
    is_remote: Option<bool>,
    #[serde(default)]
    job_url: Option<String>,
    #[serde(default)]
    apply_url: Option<String>,
    #[serde(default)]
    description_plain: Option<String>,
    #[serde(default)]
    description_html: Option<String>,
}

#[async_trait]
impl Source for AshbySource {
    fn name(&self) -> &str {
        "ashby"
    }

    #[instrument(skip(self, ctx))]
    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        let mut all = Vec::new();
        for board in &self.boards {
            let url = format!("{}/{}?includeCompensation=true", self.base_url, board);
            debug!("Fetching Ashby board {}", url);
            match self.client.get(&url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = resp.text().await?;
                    let mut items = Self::parse_board_json(board, &body, ctx)?;
                    all.append(&mut items);
                }
                Ok(resp) => warn!("Ashby board '{}' returned {}", board, resp.status()),
                Err(e) => warn!("Ashby board '{}' failed: {}", board, e),
            }
            if all.len() >= ctx.max_results {
                all.truncate(ctx.max_results);
                break;
            }
        }
        Ok(all)
    }
}

// ---------------------------------------------------------------------------
// Workable
// ---------------------------------------------------------------------------

/// Fetches public job postings from Workable (`apply.workable.com/api/v1/widget/accounts/{account}`).
pub struct WorkableSource {
    client: reqwest::Client,
    accounts: Vec<String>,
    base_url: String,
}

impl WorkableSource {
    pub fn new(accounts: Vec<String>) -> anyhow::Result<Self> {
        Ok(Self {
            client: build_http_client()?,
            accounts,
            base_url: "https://apply.workable.com/api/v1/widget/accounts".to_string(),
        })
    }

    pub fn parse_widget_json(
        account: &str,
        body: &str,
        ctx: &SourceContext,
    ) -> anyhow::Result<Vec<Opportunity>> {
        let resp: WorkableWidgetResponse = serde_json::from_str(body)?;
        let company = resp.name.unwrap_or_else(|| account.to_string());
        let mut opps = Vec::new();

        for job in resp.jobs {
            let location = job
                .location
                .as_ref()
                .and_then(|l| l.location_str.clone().or_else(|| l.city.clone()));
            let description = job.description.as_deref().map(html_to_text);
            let hay = format!(
                "{} {} {}",
                job.title,
                location.as_deref().unwrap_or(""),
                description.as_deref().unwrap_or("")
            );
            if !matches_filters(&hay, &ctx.filters) {
                continue;
            }

            let mut opp = Opportunity::new(job.title, company.clone(), SourceKind::Workable);
            let sid = job
                .shortcode
                .unwrap_or_else(|| opp.title.to_lowercase().replace(' ', "-"));
            opp.source_id = Some(format!("workable:{}:{}", account, sid));
            opp.url = job.url.or(job.application_url);
            opp.location = location;
            opp.remote = job.telecommuting;
            opp.description = description;
            opp.tags = vec!["workable".to_string(), account.to_string()];
            opps.push(opp);
            if opps.len() >= ctx.max_results {
                break;
            }
        }
        Ok(opps)
    }
}

#[derive(Debug, Deserialize)]
struct WorkableWidgetResponse {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    jobs: Vec<WorkableJob>,
}

#[derive(Debug, Deserialize)]
struct WorkableJob {
    title: String,
    #[serde(default)]
    shortcode: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    application_url: Option<String>,
    #[serde(default)]
    telecommuting: Option<bool>,
    #[serde(default)]
    location: Option<WorkableLocation>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WorkableLocation {
    #[serde(default)]
    location_str: Option<String>,
    #[serde(default)]
    city: Option<String>,
}

#[async_trait]
impl Source for WorkableSource {
    fn name(&self) -> &str {
        "workable"
    }

    #[instrument(skip(self, ctx))]
    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        let mut all = Vec::new();
        for account in &self.accounts {
            let url = format!("{}/{}?details=true", self.base_url, account);
            debug!("Fetching Workable widget {}", url);
            match self.client.get(&url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = resp.text().await?;
                    let mut items = Self::parse_widget_json(account, &body, ctx)?;
                    all.append(&mut items);
                }
                Ok(resp) => warn!("Workable account '{}' returned {}", account, resp.status()),
                Err(e) => warn!("Workable account '{}' failed: {}", account, e),
            }
            if all.len() >= ctx.max_results {
                all.truncate(ctx.max_results);
                break;
            }
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_greenhouse_parsing() {
        let json = r#"{"jobs":[{"id":123,"title":"Backend Rust Engineer","absolute_url":"https://boards.greenhouse.io/acme/jobs/123","location":{"name":"Remote"},"content":"<p>Build <b>fast</b> APIs.</p>"}]}"#;
        let opps =
            GreenhouseSource::parse_board_json("acme", json, &SourceContext::default()).unwrap();
        assert_eq!(opps.len(), 1);
        assert_eq!(opps[0].source_id.as_deref(), Some("gh:acme:123"));
        assert_eq!(opps[0].remote, Some(true));
        assert_eq!(opps[0].description.as_deref(), Some("Build fast APIs."));
    }

    #[test]
    fn test_lever_parsing() {
        let json = r#"[{"id":"abc-1","text":"Founding Systems Engineer","hostedUrl":"https://jobs.lever.co/acme/abc-1","descriptionPlain":"Work on distributed storage","categories":{"location":"San Francisco","team":"Infra"}}]"#;
        let opps =
            LeverSource::parse_postings_json("acme", json, &SourceContext::default()).unwrap();
        assert_eq!(opps.len(), 1);
        assert_eq!(opps[0].title, "Founding Systems Engineer");
        assert_eq!(opps[0].source_id.as_deref(), Some("lever:acme:abc-1"));
        assert!(opps[0].tags.contains(&"Infra".to_string()));
    }

    #[test]
    fn test_ashby_parsing() {
        let json = r#"{"jobs":[{"id":"ash-1","title":"Staff Rust Engineer","location":"Remote - US","department":"Platform","isRemote":true,"jobUrl":"https://jobs.ashbyhq.com/acme/ash-1","descriptionPlain":"Async Rust services"}]}"#;
        let opps = AshbySource::parse_board_json("acme", json, &SourceContext::default()).unwrap();
        assert_eq!(opps.len(), 1);
        assert_eq!(opps[0].remote, Some(true));
        assert_eq!(opps[0].source_id.as_deref(), Some("ashby:acme:ash-1"));
    }

    #[test]
    fn test_workable_parsing() {
        let json = r#"{"name":"Acme Labs","jobs":[{"title":"Platform Engineer","shortcode":"SC01","url":"https://apply.workable.com/acme/j/SC01","telecommuting":true,"location":{"location_str":"London, UK"},"description":"<p>Rust microservices</p>"}]}"#;
        let opps =
            WorkableSource::parse_widget_json("acme", json, &SourceContext::default()).unwrap();
        assert_eq!(opps.len(), 1);
        assert_eq!(opps[0].company, "Acme Labs");
        assert_eq!(opps[0].source_id.as_deref(), Some("workable:acme:SC01"));
    }
}
