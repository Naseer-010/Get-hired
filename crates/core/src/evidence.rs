use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::types::Id;

/// An atomic, verifiable fact from the user's profile.
///
/// Every claim in an outgoing message must trace back to one of these,
/// ensuring all outreach is grounded in truth.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    #[serde(default)]
    pub id: Id,
    pub category: EvidenceCategory,
    pub claim: String,
    pub source: String,
    pub details: Option<String>,
    pub embedding: Option<Vec<f64>>,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
}

/// Category of an evidence entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceCategory {
    Project,
    Experience,
    Skill,
    Education,
    Achievement,
    Credential,
    Leadership,
    OpenSource,
    Publication,
    Custom(String),
}

impl EvidenceCategory {
    /// Return the canonical snake_case category name for storage.
    pub fn as_str(&self) -> String {
        match self {
            Self::Project => "project".to_string(),
            Self::Experience => "experience".to_string(),
            Self::Skill => "skill".to_string(),
            Self::Education => "education".to_string(),
            Self::Achievement => "achievement".to_string(),
            Self::Credential => "credential".to_string(),
            Self::Leadership => "leadership".to_string(),
            Self::OpenSource => "open_source".to_string(),
            Self::Publication => "publication".to_string(),
            Self::Custom(s) => format!("custom:{}", s),
        }
    }
}

impl Evidence {
    /// Create a new evidence entry.
    pub fn new(
        category: EvidenceCategory,
        claim: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        Self {
            id: Id::new(),
            category,
            claim: claim.into(),
            source: source.into(),
            details: None,
            embedding: None,
            created_at: Utc::now(),
        }
    }

    /// Attach human-readable details to this evidence.
    pub fn with_details(mut self, details: impl Into<String>) -> Self {
        self.details = Some(details.into());
        self
    }

    /// Attach a pre-computed embedding vector to this evidence.
    pub fn with_embedding(mut self, embedding: Vec<f64>) -> Self {
        self.embedding = Some(embedding);
        self
    }
}

/// The evidence bank: a searchable collection of verified facts.
///
/// Used to ground all outgoing messages in verifiable claims
/// from the user's resume, projects, and achievements.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EvidenceBank {
    #[serde(default)]
    pub entries: Vec<Evidence>,
}

impl EvidenceBank {
    /// Create a new, empty evidence bank.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an evidence entry to the bank.
    pub fn add(&mut self, evidence: Evidence) {
        self.entries.push(evidence);
    }

    /// Find evidence matching a query string via keyword matching.
    pub fn search(&self, query: &str) -> Vec<&Evidence> {
        let query_lower = query.to_lowercase();
        let keywords: Vec<&str> = query_lower.split_whitespace().collect();
        if keywords.is_empty() {
            return vec![];
        }

        let mut results: Vec<(&Evidence, usize)> = self
            .entries
            .iter()
            .filter_map(|e| {
                let text = format!(
                    "{} {} {}",
                    e.claim.to_lowercase(),
                    e.source.to_lowercase(),
                    e.details.as_deref().unwrap_or("").to_lowercase()
                );
                let matches = keywords.iter().filter(|k| text.contains(**k)).count();
                if matches > 0 {
                    Some((e, matches))
                } else {
                    None
                }
            })
            .collect();

        results.sort_by_key(|a| std::cmp::Reverse(a.1));
        results.into_iter().map(|(e, _)| e).collect()
    }

    /// Find evidence by category.
    pub fn by_category(&self, category: &EvidenceCategory) -> Vec<&Evidence> {
        self.entries
            .iter()
            .filter(|e| std::mem::discriminant(&e.category) == std::mem::discriminant(category))
            .collect()
    }

    /// Compute cosine similarity between two embedding vectors.
    pub fn cosine_similarity(a: &[f64], b: &[f64]) -> f64 {
        if a.len() != b.len() || a.is_empty() {
            return 0.0;
        }
        let dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        let mag_a: f64 = a.iter().map(|x| x * x).sum::<f64>().sqrt();
        let mag_b: f64 = b.iter().map(|x| x * x).sum::<f64>().sqrt();
        if mag_a == 0.0 || mag_b == 0.0 {
            return 0.0;
        }
        dot / (mag_a * mag_b)
    }

    /// Search by embedding similarity, returning the top-k most similar entries.
    pub fn search_by_embedding(
        &self,
        query_embedding: &[f64],
        top_k: usize,
    ) -> Vec<(&Evidence, f64)> {
        let mut scored: Vec<(&Evidence, f64)> = self
            .entries
            .iter()
            .filter_map(|e| {
                e.embedding.as_ref().map(|emb| {
                    let sim = Self::cosine_similarity(emb, query_embedding);
                    (e, sim)
                })
            })
            .collect();

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(top_k);
        scored
    }

    /// Validate that all referenced evidence IDs exist in the bank.
    pub fn validate_refs(&self, refs: &[Id]) -> Result<(), CoreError> {
        for r in refs {
            if !self.entries.iter().any(|e| e.id == *r) {
                return Err(CoreError::EvidenceBank(format!(
                    "Evidence reference {} not found in bank",
                    r
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_evidence_search_and_validation() {
        let mut bank = EvidenceBank::new();
        let e1 = Evidence::new(
            EvidenceCategory::Project,
            "Built distributed cache in Rust",
            "github",
        )
        .with_details("Consistent hashing over tokio and gRPC")
        .with_embedding(vec![1.0, 0.0, 0.0]);
        let e2 = Evidence::new(
            EvidenceCategory::Skill,
            "Proficient in PostgreSQL",
            "resume",
        )
        .with_embedding(vec![0.0, 1.0, 0.0]);

        let id1 = e1.id;
        bank.add(e1);
        bank.add(e2);

        let hits = bank.search("rust cache");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, id1);

        let emb_hits = bank.search_by_embedding(&[0.9, 0.1, 0.0], 1);
        assert_eq!(emb_hits.len(), 1);
        assert_eq!(emb_hits[0].0.id, id1);
        assert!(emb_hits[0].1 > 0.9);

        assert!(bank.validate_refs(&[id1]).is_ok());
        assert!(bank.validate_refs(&[Id::new()]).is_err());
    }
}
