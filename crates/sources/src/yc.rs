//! Y Combinator Company Directory source via the public `yc-oss` JSON API.

use async_trait::async_trait;
use serde::Deserialize;
use tracing::{debug, instrument};

use get_hired_core::traits::{Source, SourceContext};
use get_hired_core::types::{Opportunity, SourceKind};

use crate::{build_http_client, matches_filters};

pub const DEFAULT_YC_HIRING_URL: &str = "https://yc-oss.github.io/api/companies/hiring.json";

/// Discovers actively hiring Y Combinator startups.
pub struct YcSource {
    client: reqwest::Client,
    endpoint: String,
    batches: Vec<String>,
}

impl YcSource {
    /// Create a YC directory source targeting the public `yc-oss` hiring endpoint.
    pub fn new() -> anyhow::Result<Self> {
        Self::with_endpoint(DEFAULT_YC_HIRING_URL, vec![])
    }

    /// Create a YC source with an optional endpoint override and batch filter
    /// (supports both `"W25"` shorthand and full `"Winter 2025"` strings).
    pub fn with_endpoint(
        endpoint: impl Into<String>,
        batches: Vec<String>,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            client: build_http_client()?,
            endpoint: endpoint.into(),
            batches,
        })
    }

    /// Parse raw JSON array from `yc-oss` into normalized [`Opportunity`] items,
    /// prioritized by most recently launched companies first.
    pub fn parse_companies_json(
        &self,
        body: &str,
        ctx: &SourceContext,
    ) -> anyhow::Result<Vec<Opportunity>> {
        let mut companies: Vec<YcCompany> = serde_json::from_str(body)?;
        // Prioritize newest startups first
        companies.sort_by_key(|a| std::cmp::Reverse(a.launched_at.unwrap_or(0)));

        let mut results = Vec::new();
        for c in companies {
            if c.is_hiring == Some(false) {
                continue;
            }
            if !self.batches.is_empty() {
                let batch_match = c
                    .batch
                    .as_deref()
                    .map(|b| self.batches.iter().any(|want| batch_matches(b, want)))
                    .unwrap_or(false);
                if !batch_match {
                    continue;
                }
            }

            let searchable = format!(
                "{} {} {} {} {}",
                c.name,
                c.one_liner.as_deref().unwrap_or(""),
                c.long_description.as_deref().unwrap_or(""),
                c.industries.join(" "),
                c.tags.join(" ")
            );
            if !matches_filters(&searchable, &ctx.filters) {
                continue;
            }

            results.push(c.into_opportunity());
            if results.len() >= ctx.max_results {
                break;
            }
        }

        Ok(results)
    }
}

/// Match full YC batch names (`"Winter 2025"`) against either full names or shorthand (`"W25"`).
fn batch_matches(actual: &str, want: &str) -> bool {
    let a = actual.trim().to_lowercase();
    let w = want.trim().to_lowercase();
    if a == w {
        return true;
    }
    if let Some(expanded) = expand_yc_shorthand(&w) {
        return a == expanded;
    }
    false
}

fn expand_yc_shorthand(short: &str) -> Option<String> {
    let bytes = short.as_bytes();
    if bytes.len() < 3 || bytes.len() > 4 {
        return None;
    }
    let (season, year_digits) = if let Some(rest) = short.strip_prefix("sp") {
        ("spring", rest)
    } else {
        let season = match short.chars().next()? {
            'w' => "winter",
            's' => "summer",
            'f' => "fall",
            'x' => "spring",
            _ => return None,
        };
        (season, &short[1..])
    };
    if year_digits.len() == 2 && year_digits.chars().all(|c| c.is_ascii_digit()) {
        Some(format!("{} 20{}", season, year_digits))
    } else {
        None
    }
}

#[derive(Debug, Deserialize)]
struct YcCompany {
    id: serde_json::Value,
    name: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    website: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    all_locations: Option<String>,
    #[serde(default)]
    long_description: Option<String>,
    #[serde(default)]
    one_liner: Option<String>,
    #[serde(default)]
    team_size: Option<u64>,
    #[serde(default)]
    batch: Option<String>,
    #[serde(default)]
    launched_at: Option<i64>,
    #[serde(default)]
    industries: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    regions: Vec<String>,
    #[serde(default)]
    stage: Option<String>,
    #[serde(default, rename = "isHiring", alias = "is_hiring")]
    is_hiring: Option<bool>,
}

impl YcCompany {
    fn into_opportunity(self) -> Opportunity {
        let title = match (&self.batch, &self.one_liner) {
            (Some(b), Some(ol)) if !ol.is_empty() => format!("YC {} — {}", b, ol),
            (Some(b), _) => format!("YC {} Startup Opportunity", b),
            (_, Some(ol)) if !ol.is_empty() => ol.clone(),
            _ => "YC Startup Opportunity".to_string(),
        };

        let mut opp = Opportunity::new(title, self.name.clone(), SourceKind::YcDirectory);
        let id_str = self
            .id
            .as_u64()
            .map(|n| n.to_string())
            .or_else(|| self.id.as_str().map(|s| s.to_string()))
            .or_else(|| self.slug.clone())
            .unwrap_or_else(|| self.name.to_lowercase().replace(' ', "-"));

        opp.source_id = Some(format!("yc:{}", id_str));
        let yc_url = self.url.clone().or_else(|| {
            self.slug
                .as_ref()
                .map(|s| format!("https://www.ycombinator.com/companies/{}", s))
        });
        opp.url = self
            .website
            .clone()
            .filter(|w| !w.trim().is_empty())
            .or_else(|| yc_url.clone());
        opp.location = self.all_locations.clone();
        opp.remote = self
            .all_locations
            .as_deref()
            .map(|l| l.to_lowercase().contains("remote"));

        let mut desc_parts = Vec::new();
        if let Some(ref ol) = self.one_liner {
            if !ol.is_empty() {
                desc_parts.push(ol.clone());
            }
        }
        if let Some(ref ld) = self.long_description {
            if !ld.is_empty() {
                desc_parts.push(ld.clone());
            }
        }
        if let Some(ts) = self.team_size {
            desc_parts.push(format!("Team size: ~{}", ts));
        }
        if let Some(ref st) = self.stage {
            desc_parts.push(format!("Stage: {}", st));
        }
        if !desc_parts.is_empty() {
            opp.description = Some(desc_parts.join("\n\n"));
        }

        let mut tags = Vec::new();
        if let Some(ref b) = self.batch {
            tags.push(format!("yc:{}", b));
        }
        if let Some(ref st) = self.stage {
            tags.push(st.clone());
        }
        tags.extend(self.industries.clone());
        tags.extend(self.tags.clone());
        opp.tags = tags;

        opp.raw_data = Some(serde_json::json!({
            "slug": self.slug,
            "batch": self.batch,
            "stage": self.stage,
            "team_size": self.team_size,
            "regions": self.regions,
            "website": self.website,
            "yc_url": yc_url,
        }));

        opp
    }
}

#[async_trait]
impl Source for YcSource {
    fn name(&self) -> &str {
        "yc_directory"
    }

    #[instrument(skip(self, ctx))]
    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        debug!("Fetching YC companies from {}", self.endpoint);
        let resp = self.client.get(&self.endpoint).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("YC directory fetch failed with status {}", resp.status());
        }
        let body = resp.text().await?;
        self.parse_companies_json(&body, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_yc_companies_json() {
        let sample = r#"[
            {
                "id": 2845,
                "name": "Oxide Labs",
                "slug": "oxide-labs",
                "website": "https://oxidelabs.dev",
                "all_locations": "San Francisco, CA / Remote",
                "one_liner": "Rust cloud runtime for AI agents",
                "long_description": "Building sandboxed Rust execution environments.",
                "team_size": 12,
                "batch": "Winter 2025",
                "launched_at": 1738000000,
                "industries": ["Developer Tools", "Infrastructure"],
                "regions": ["United States"],
                "stage": "Early",
                "isHiring": true
            },
            {
                "id": 9999,
                "name": "ClosedCo",
                "batch": "Winter 2025",
                "isHiring": false
            }
        ]"#;

        let src = YcSource::with_endpoint(DEFAULT_YC_HIRING_URL, vec!["W25".to_string()]).unwrap();
        let ctx = SourceContext::default();
        let opps = src.parse_companies_json(sample, &ctx).unwrap();
        assert_eq!(opps.len(), 1);
        assert_eq!(opps[0].company, "Oxide Labs");
        assert_eq!(opps[0].source_id.as_deref(), Some("yc:2845"));
        assert_eq!(opps[0].remote, Some(true));
        assert!(opps[0].tags.contains(&"yc:Winter 2025".to_string()));
    }
}
