//! Opportunity discovery sources for `get-hired`.
//!
//! Implements [`get_hired_core::traits::Source`] across:
//! - YC Company Directory (`yc-oss` public JSON API)
//! - Hacker News "Who is hiring" (HN Algolia API)
//! - Public ATS JSON endpoints (Greenhouse, Lever, Ashby, Workable)
//! - Funding news RSS / Atom feeds (`feed-rs`)
//! - Offline `FauxSource` for deterministic tests

pub mod ats;
pub mod faux;
pub mod hn;
pub mod remotive;
pub mod rss;
pub mod yc;

pub use ats::{AshbySource, GreenhouseSource, LeverSource, WorkableSource};
pub use faux::FauxSource;
pub use hn::HnSource;
pub use remotive::RemotiveSource;
pub use rss::RssSource;
pub use yc::{YcSource, DEFAULT_YC_HIRING_URL};

use scraper::Html;

/// Build a shared HTTP client with sensible defaults for public APIs.
pub(crate) fn build_http_client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent("get-hired/0.1 (+https://github.com/get-hired)")
        .timeout(std::time::Duration::from_secs(30))
        .build()?)
}

/// Convert an HTML snippet to normalized plain text using `scraper`.
pub(crate) fn html_to_text(html: &str) -> String {
    let frag = Html::parse_fragment(html);
    frag.root_element()
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Check if an opportunity text matches optional keyword filters (`ctx.filters`).
pub(crate) fn matches_filters(haystack: &str, filters: &[String]) -> bool {
    if filters.is_empty() {
        return true;
    }
    let lower = haystack.to_lowercase();
    filters.iter().any(|f| lower.contains(&f.to_lowercase()))
}
