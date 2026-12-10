//! Hacker News "Who is hiring" source via the official Algolia HN Search API.

use async_trait::async_trait;
use serde::Deserialize;
use tracing::{debug, instrument};

use get_hired_core::traits::{Source, SourceContext};
use get_hired_core::types::{Contact, Opportunity, SourceKind};

use crate::{build_http_client, html_to_text, matches_filters};

pub const DEFAULT_HN_ALGOLIA_BASE: &str = "https://hn.algolia.com/api/v1";

/// Discovers job postings from the latest HN "Who is hiring?" monthly thread.
pub struct HnSource {
    client: reqwest::Client,
    api_base: String,
}

impl HnSource {
    pub fn new() -> anyhow::Result<Self> {
        Self::with_base_url(DEFAULT_HN_ALGOLIA_BASE)
    }

    pub fn with_base_url(api_base: impl Into<String>) -> anyhow::Result<Self> {
        Ok(Self {
            client: build_http_client()?,
            api_base: api_base.into().trim_end_matches('/').to_string(),
        })
    }

    /// Parse an Algolia `/items/{id}` JSON response into normalized [`Opportunity`] items.
    pub fn parse_thread_json(
        &self,
        body: &str,
        ctx: &SourceContext,
    ) -> anyhow::Result<Vec<Opportunity>> {
        let item: HnItemResponse = serde_json::from_str(body)?;
        let mut results = Vec::new();

        for child in item.children {
            let raw_html = match child.text.as_deref() {
                Some(t) if !t.trim().is_empty() => t,
                _ => continue,
            };

            let plain = html_to_text(raw_html);
            if plain.len() < 30 {
                continue;
            }

            if !matches_filters(&plain, &ctx.filters) {
                continue;
            }

            let opp = parse_comment_to_opportunity(child.id, child.author, raw_html, &plain);
            results.push(opp);
            if results.len() >= ctx.max_results {
                break;
            }
        }

        Ok(results)
    }
}

#[derive(Debug, Deserialize)]
struct AlgoliaSearchResponse {
    hits: Vec<AlgoliaHit>,
}

#[derive(Debug, Deserialize)]
struct AlgoliaHit {
    #[serde(rename = "objectID")]
    object_id: String,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HnItemResponse {
    #[serde(default)]
    children: Vec<HnComment>,
}

#[derive(Debug, Deserialize)]
struct HnComment {
    id: u64,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    text: Option<String>,
}

/// Extract company, role title, URL, remote flag, and email hints from a standard HN comment.
///
/// Most HN "Who is hiring" posts start with pipe-separated headers like:
/// `Company Name | Role Title | Location (Remote) | https://company.com | Salary`
fn parse_comment_to_opportunity(
    comment_id: u64,
    author: Option<String>,
    raw_html: &str,
    plain: &str,
) -> Opportunity {
    let first_line = raw_html
        .split("<p>")
        .next()
        .map(html_to_text)
        .unwrap_or_else(|| plain.to_string());

    let segments: Vec<&str> = first_line
        .split('|')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    let company = segments
        .first()
        .map(|s| s.chars().take(80).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("HN Poster ({})", author.as_deref().unwrap_or("unknown")));

    let title = segments
        .get(1)
        .map(|s| s.chars().take(120).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Engineering Role (HN Who is Hiring)".to_string());

    let location = segments.get(2).map(|s| (*s).to_string());
    let lower = plain.to_lowercase();
    let remote = Some(lower.contains("remote"));

    let url = extract_first_url(plain)
        .unwrap_or_else(|| format!("https://news.ycombinator.com/item?id={}", comment_id));

    let mut opp = Opportunity::new(title, company.clone(), SourceKind::HackerNews);
    opp.source_id = Some(format!("hn:{}", comment_id));
    opp.url = Some(url);
    opp.description = Some(plain.to_string());
    opp.location = location;
    opp.remote = remote;
    opp.tags = vec!["hn_whoishiring".to_string()];

    if let Some(email) = extract_first_email(plain) {
        let mut contact = Contact::new(format!("{} Hiring", company));
        contact.email = Some(email);
        contact.company = Some(company);
        contact.notes = author.as_ref().map(|a| format!("HN user: {}", a));
        opp.contacts.push(contact);
    }

    opp.raw_data = Some(serde_json::json!({
        "hn_comment_id": comment_id,
        "hn_author": author,
        "hn_url": format!("https://news.ycombinator.com/item?id={}", comment_id),
    }));

    opp
}

fn extract_first_url(text: &str) -> Option<String> {
    for tok in text.split_whitespace() {
        let clean =
            tok.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | '.' | ';' | '<' | '>'));
        if clean.starts_with("https://") || clean.starts_with("http://") {
            return Some(clean.to_string());
        }
    }
    None
}

fn extract_first_email(text: &str) -> Option<String> {
    for tok in text.split_whitespace() {
        let clean =
            tok.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | '.' | ';' | '<' | '>' | ':'));
        if clean.contains('@') && clean.contains('.') && !clean.starts_with('@') {
            if let Some((_, domain)) = clean.split_once('@') {
                if domain.contains('.') && !domain.contains('/') {
                    return Some(clean.to_string());
                }
            }
        }
    }
    None
}

#[async_trait]
impl Source for HnSource {
    fn name(&self) -> &str {
        "hacker_news"
    }

    #[instrument(skip(self, ctx))]
    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        let search_url = format!(
            "{}/search_by_date?query=hiring&tags=author_whoishiring,story",
            self.api_base
        );
        debug!("Searching latest HN Who is Hiring story at {}", search_url);

        let resp = self.client.get(&search_url).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("HN Algolia search failed with status {}", resp.status());
        }
        let search: AlgoliaSearchResponse = resp.json().await?;

        let latest = search
            .hits
            .into_iter()
            .find(|h| {
                h.title
                    .as_deref()
                    .map(|t| t.to_lowercase().contains("who is hiring"))
                    .unwrap_or(true)
            })
            .ok_or_else(|| anyhow::anyhow!("No HN 'Who is hiring' story found"))?;

        let item_url = format!("{}/items/{}", self.api_base, latest.object_id);
        debug!("Fetching HN thread {}", item_url);
        let item_resp = self.client.get(&item_url).send().await?;
        if !item_resp.status().is_success() {
            anyhow::bail!(
                "HN Algolia item fetch failed with status {}",
                item_resp.status()
            );
        }
        let body = item_resp.text().await?;
        self.parse_thread_json(&body, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_hn_thread_json() {
        let sample = r#"{
            "id": 40000001,
            "children": [
                {
                    "id": 40000099,
                    "author": "cto_user",
                    "text": "FerrisCompute | Senior Rust Systems Engineer | Remote (US/EU) | https://ferriscompute.io<p>Building distributed GPU schedulers in Rust. Email founders@ferriscompute.io to chat."
                },
                {
                    "id": 40000100,
                    "author": "short",
                    "text": "too short"
                }
            ]
        }"#;

        let src = HnSource::new().unwrap();
        let opps = src
            .parse_thread_json(sample, &SourceContext::default())
            .unwrap();
        assert_eq!(opps.len(), 1);
        assert_eq!(opps[0].company, "FerrisCompute");
        assert_eq!(opps[0].title, "Senior Rust Systems Engineer");
        assert_eq!(opps[0].remote, Some(true));
        assert_eq!(opps[0].url.as_deref(), Some("https://ferriscompute.io"));
        assert_eq!(opps[0].contacts.len(), 1);
        assert_eq!(
            opps[0].contacts[0].email.as_deref(),
            Some("founders@ferriscompute.io")
        );
    }
}
