//! Deterministic offline `FauxSource` for tests and offline `--faux` pipeline runs.

use async_trait::async_trait;

use get_hired_core::traits::{Source, SourceContext};
use get_hired_core::types::{Contact, Opportunity, SourceKind};

/// Returns pre-seeded or default sample opportunities without network requests.
pub struct FauxSource {
    items: Vec<Opportunity>,
}

impl FauxSource {
    /// Create a `FauxSource` populated with realistic YC, HN, and ATS sample opportunities.
    pub fn new() -> Self {
        let mut yc = Opportunity::new(
            "Founding Rust Systems Engineer",
            "HyperionDB",
            SourceKind::YcDirectory,
        );
        yc.source_id = Some("faux:yc:hyperiondb".to_string());
        yc.url = Some("https://example.com/hyperiondb".to_string());
        yc.location = Some("San Francisco, CA / Remote".to_string());
        yc.remote = Some(true);
        yc.description = Some(
            "YC W25 startup building a low-latency distributed storage engine in Rust and tokio."
                .to_string(),
        );
        yc.tags = vec![
            "yc:W25".to_string(),
            "Early".to_string(),
            "Infrastructure".to_string(),
        ];

        let mut hn = Opportunity::new(
            "Senior Backend Engineer (Rust / Distributed Cache)",
            "PulseStream",
            SourceKind::HackerNews,
        );
        hn.source_id = Some("faux:hn:40012345".to_string());
        hn.url = Some("https://example.com/pulsestream".to_string());
        hn.location = Some("Remote".to_string());
        hn.remote = Some(true);
        hn.description = Some(
            "High-throughput real-time event pipeline processing 10M+ events/day in Rust and PostgreSQL. Elena Vance, CTO: elena@pulsestream.example."
                .to_string(),
        );
        hn.tags = vec!["hn_whoishiring".to_string()];
        let mut founder = Contact::new("Elena Vance");
        founder.email = Some("elena@pulsestream.example".to_string());
        founder.role = Some("Co-founder & CTO".to_string());
        founder.company = Some("PulseStream".to_string());
        hn.contacts.push(founder);

        let mut gh = Opportunity::new(
            "Junior Marketing Coordinator",
            "RetailCorp",
            SourceKind::Greenhouse,
        );
        gh.source_id = Some("faux:gh:retailcorp".to_string());
        gh.url = Some("https://example.com/retailcorp".to_string());
        gh.location = Some("Chicago, IL (On-site)".to_string());
        gh.remote = Some(false);
        gh.description = Some("Manage social campaigns and trade shows.".to_string());

        Self {
            items: vec![yc, hn, gh],
        }
    }

    pub fn with_items(items: Vec<Opportunity>) -> Self {
        Self { items }
    }
}

impl Default for FauxSource {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Source for FauxSource {
    fn name(&self) -> &str {
        "faux"
    }

    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        Ok(self.items.iter().take(ctx.max_results).cloned().collect())
    }
}
