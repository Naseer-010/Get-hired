use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::evidence::{Evidence, EvidenceBank, EvidenceCategory};
use crate::types::{Id, SafetyLimits, ScoringRubric};

/// The user's complete profile, parsed from resume, GitHub, and project notes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserProfile {
    #[serde(default)]
    pub id: Id,
    pub name: String,
    pub email: String,
    pub phone: Option<String>,
    pub location: Option<String>,
    pub headline: Option<String>,
    pub summary: Option<String>,
    pub github: Option<String>,
    pub linkedin: Option<String>,
    pub twitter: Option<String>,
    pub website: Option<String>,
    #[serde(default)]
    pub resume_path: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub experiences: Vec<Experience>,
    #[serde(default)]
    pub education: Vec<Education>,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub preferences: JobPreferences,
    #[serde(default)]
    pub rubric: ScoringRubric,
    #[serde(default)]
    pub safety_limits: SafetyLimits,
    #[serde(skip)]
    pub evidence_bank: EvidenceBank,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
    #[serde(default = "Utc::now")]
    pub updated_at: DateTime<Utc>,
}

impl UserProfile {
    /// Create a new user profile with the given name and email.
    pub fn new(name: impl Into<String>, email: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            id: Id::new(),
            name: name.into(),
            email: email.into(),
            phone: None,
            location: None,
            headline: None,
            summary: None,
            github: None,
            linkedin: None,
            twitter: None,
            website: None,
            resume_path: None,
            skills: vec![],
            experiences: vec![],
            education: vec![],
            projects: vec![],
            preferences: JobPreferences::default(),
            rubric: ScoringRubric::default(),
            safety_limits: SafetyLimits::default(),
            evidence_bank: EvidenceBank::new(),
            created_at: now,
            updated_at: now,
        }
    }

    /// Build the evidence bank from profile data.
    ///
    /// Extracts atomic, verifiable facts from skills, work experiences,
    /// experience highlights, projects, project highlights, and education.
    pub fn build_evidence_bank(&mut self) {
        self.evidence_bank = EvidenceBank::new();

        // Add skills
        for skill in &self.skills {
            self.evidence_bank.add(Evidence::new(
                EvidenceCategory::Skill,
                format!("Proficient in {}", skill),
                "profile",
            ));
        }

        // Add experiences and their atomic achievement highlights
        for exp in &self.experiences {
            let claim = format!("{} at {}", exp.title, exp.company);
            let mut evidence = Evidence::new(EvidenceCategory::Experience, claim, "resume");
            if let Some(ref desc) = exp.description {
                evidence = evidence.with_details(desc.clone());
            }
            self.evidence_bank.add(evidence);

            for highlight in &exp.highlights {
                self.evidence_bank.add(
                    Evidence::new(
                        EvidenceCategory::Achievement,
                        highlight.clone(),
                        format!("resume:{}", exp.company),
                    )
                    .with_details(format!("Role: {} at {}", exp.title, exp.company)),
                );
            }
        }

        // Add projects and their atomic highlights
        for proj in &self.projects {
            let claim = format!("Built {}", proj.name);
            let mut evidence = Evidence::new(EvidenceCategory::Project, claim, "profile");
            let mut detail_parts = Vec::new();
            if let Some(ref desc) = proj.description {
                detail_parts.push(desc.clone());
            }
            if !proj.tech_stack.is_empty() {
                detail_parts.push(format!("Tech stack: {}", proj.tech_stack.join(", ")));
            }
            if !detail_parts.is_empty() {
                evidence = evidence.with_details(detail_parts.join(" | "));
            }
            self.evidence_bank.add(evidence);

            for highlight in &proj.highlights {
                self.evidence_bank.add(
                    Evidence::new(
                        EvidenceCategory::Achievement,
                        highlight.clone(),
                        format!("project:{}", proj.name),
                    )
                    .with_details(format!("Project: {}", proj.name)),
                );
            }
        }

        // Add education
        for edu in &self.education {
            let claim = format!("{} in {} from {}", edu.degree, edu.field, edu.institution);
            self.evidence_bank
                .add(Evidence::new(EvidenceCategory::Education, claim, "resume"));
        }
    }
}

/// A work experience entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Experience {
    pub title: String,
    pub company: String,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub description: Option<String>,
    #[serde(default)]
    pub highlights: Vec<String>,
}

/// An education entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Education {
    pub institution: String,
    pub degree: String,
    pub field: String,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub gpa: Option<String>,
}

/// A project entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub description: Option<String>,
    pub url: Option<String>,
    pub repo: Option<String>,
    #[serde(default)]
    pub tech_stack: Vec<String>,
    #[serde(default)]
    pub highlights: Vec<String>,
}

/// User's job search preferences.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JobPreferences {
    pub roles: Vec<String>,
    pub locations: Vec<String>,
    pub remote_only: bool,
    pub min_company_size: Option<u32>,
    pub max_company_size: Option<u32>,
    pub preferred_stages: Vec<String>,
    pub excluded_companies: Vec<String>,
    pub interests: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval::{ApprovalDecision, ApprovalGate};

    #[test]
    fn test_minimal_profile_deserialization_and_evidence_bank() {
        let json = r#"{
            "name": "Ada Lovelace",
            "email": "ada@analytical.io",
            "skills": ["Rust", "SQLite"],
            "experiences": [
                {
                    "title": "Systems Engineer",
                    "company": "Babbage Labs",
                    "description": "Built execution engine",
                    "highlights": ["Cut latency by 45%"]
                }
            ],
            "projects": [
                {
                    "name": "engine-rs",
                    "description": "Fast async runtime",
                    "tech_stack": ["Rust", "tokio"],
                    "highlights": ["1k GitHub stars"]
                }
            ]
        }"#;

        let mut profile: UserProfile = serde_json::from_str(json).unwrap();
        assert_eq!(profile.name, "Ada Lovelace");
        assert!(profile.safety_limits.dry_run);

        profile.build_evidence_bank();
        // 2 skills + 1 exp + 1 exp highlight + 1 project + 1 project highlight = 6 entries
        assert_eq!(profile.evidence_bank.entries.len(), 6);
        assert_eq!(
            profile
                .evidence_bank
                .by_category(&EvidenceCategory::Achievement)
                .len(),
            2
        );
    }

    #[test]
    fn test_approval_gate_safety() {
        let mut gate = ApprovalGate::new(true);
        assert!(gate.is_dry_run());

        // Auto opt-in fails if source is not opted in
        let res = gate.mint(
            "draft-payload",
            ApprovalDecision::AutoOptIn {
                source: "yc".to_string(),
            },
        );
        assert!(res.is_err());

        // Human approval succeeds
        let approved = gate
            .mint(
                "draft-payload",
                ApprovalDecision::Human {
                    approver: "user123".to_string(),
                    channel: "telegram".to_string(),
                },
            )
            .unwrap();
        assert_eq!(approved.inner(), &"draft-payload");
        assert!(approved.is_dry_run());

        // Paused gate blocks all minting
        gate.set_paused(true);
        assert!(gate
            .mint(
                "draft-payload",
                ApprovalDecision::Human {
                    approver: "user123".to_string(),
                    channel: "telegram".to_string(),
                },
            )
            .is_err());
    }
}
