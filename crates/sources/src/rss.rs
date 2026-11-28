//! Funding news & startup RSS/Atom feed source using `feed-rs`.

use async_trait::async_trait;
use tracing::{debug, instrument, warn};

use get_hired_core::traits::{Source, SourceContext};
use get_hired_core::types::{Opportunity, SourceKind};

use crate::{build_http_client, html_to_text, matches_filters};

/// Fetches startup funding news and job announcements from configured RSS/Atom feeds.
pub struct RssSource {
    client: reqwest::Client,
    feeds: Vec<String>,
}

impl RssSource {
    pub fn new(feeds: Vec<String>) -> anyhow::Result<Self> {
        Ok(Self {
            client: build_http_client()?,
            feeds,
        })
    }

    /// Parse raw RSS/Atom XML bytes into normalized [`Opportunity`] records.
    pub fn parse_feed_bytes(
        &self,
        feed_url: &str,
        bytes: &[u8],
        ctx: &SourceContext,
    ) -> anyhow::Result<Vec<Opportunity>> {
        let feed = feed_rs::parser::parse(bytes)?;
        let feed_title = feed
            .title
            .map(|t| t.content)
            .unwrap_or_else(|| feed_url.to_string());
        let mut opps = Vec::new();

        for entry in feed.entries {
            let title = entry
                .title
                .map(|t| t.content)
                .unwrap_or_else(|| "Funding News".to_string());
            let summary = entry
                .summary
                .map(|s| html_to_text(&s.content))
                .or_else(|| {
                    entry
                        .content
                        .and_then(|c| c.body)
                        .map(|b| html_to_text(&b))
                });

            let hay = format!("{} {}", title, summary.as_deref().unwrap_or(""));
            if !matches_filters(&hay, &ctx.filters) {
                continue;
            }

            // Heuristic: use prefix before verb/dash as company hint if present
            let company = title
                .split([':', '-', '—'])
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 60)
                .unwrap_or(&feed_title)
                .to_string();

            let mut opp = Opportunity::new(title, company, SourceKind::FundingNews);
            opp.source_id = Some(format!("rss:{}", entry.id));
            opp.url = entry.links.into_iter().next().map(|l| l.href);
            opp.description = summary;
            opp.tags = vec!["funding_rss".to_string(), feed_title.clone()];
            opps.push(opp);
            if opps.len() >= ctx.max_results {
                break;
            }
        }

        Ok(opps)
    }
}

#[async_trait]
impl Source for RssSource {
    fn name(&self) -> &str {
        "funding_rss"
    }

    #[instrument(skip(self, ctx))]
    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        let mut all = Vec::new();
        for url in &self.feeds {
            debug!("Fetching RSS feed {}", url);
            match self.client.get(url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let bytes = resp.bytes().await?;
                    let mut items = self.parse_feed_bytes(url, &bytes, ctx)?;
                    all.append(&mut items);
                }
                Ok(resp) => warn!("RSS feed '{}' returned {}", url, resp.status()),
                Err(e) => warn!("RSS feed '{}' failed: {}", url, e),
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
    fn test_rss_parsing() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8" ?>
        <rss version="2.0"><channel><title>Venture Feed</title>
        <item>
          <guid>item-42</guid>
          <title>NebulaDB raises $8M Seed for Rust OLAP engine</title>
          <link>https://example.com/nebuladb</link>
          <description>&lt;p&gt;Hiring founding Rust engineers remotely.&lt;/p&gt;</description>
        </item>
        </channel></rss>"#;

        let src = RssSource::new(vec![]).unwrap();
        let opps = src
            .parse_feed_bytes("https://example.com/rss", xml, &SourceContext::default())
            .unwrap();
        assert_eq!(opps.len(), 1);
        assert_eq!(opps[0].source_id.as_deref(), Some("rss:item-42"));
        assert_eq!(
            opps[0].description.as_deref(),
            Some("Hiring founding Rust engineers remotely.")
        );
    }
}
