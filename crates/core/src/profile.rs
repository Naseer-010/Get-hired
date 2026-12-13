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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub achievements: Vec<Achievement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<Credential>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leadership: Vec<Experience>,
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
            achievements: vec![],
            credentials: vec![],
            leadership: vec![],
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
                format!("Skill: {skill}"),
                "profile",
            ));
        }

        for (exp, category) in self
            .experiences
            .iter()
            .map(|exp| (exp, EvidenceCategory::Experience))
            .chain(
                self.leadership
                    .iter()
                    .map(|exp| (exp, EvidenceCategory::Leadership)),
            )
        {
            let (claim, source) = if exp.company.trim().is_empty() {
                (exp.title.clone(), "resume:independent".to_owned())
            } else {
                (
                    format!("{} at {}", exp.title, exp.company),
                    format!("resume:{}", exp.company),
                )
            };
            let details = [
                exp.start_date.as_deref(),
                exp.end_date.as_deref(),
                exp.description.as_deref(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" | ");
            let mut evidence = Evidence::new(category.clone(), claim.clone(), "resume");
            if !details.is_empty() {
                evidence = evidence.with_details(details);
            }
            self.evidence_bank.add(evidence);

            for highlight in &exp.highlights {
                self.evidence_bank.add(
                    Evidence::new(category.clone(), highlight.clone(), &source)
                        .with_details(format!("Role: {claim}")),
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
            detail_parts.extend(proj.url.iter().cloned());
            if proj.repo != proj.url {
                detail_parts.extend(proj.repo.iter().cloned());
            }
            if !detail_parts.is_empty() {
                evidence = evidence.with_details(detail_parts.join(" | "));
            }
            self.evidence_bank.add(evidence);

            for highlight in &proj.highlights {
                self.evidence_bank.add(
                    Evidence::new(
                        EvidenceCategory::Project,
                        highlight.clone(),
                        format!("project:{}", proj.name),
                    )
                    .with_details(format!("Project: {}", proj.name)),
                );
            }
        }

        // Add education
        for edu in &self.education {
            let claim = if edu.field.is_empty() || edu.degree.ends_with(&edu.field) {
                format!("{} from {}", edu.degree, edu.institution)
            } else {
                format!("{} in {} from {}", edu.degree, edu.field, edu.institution)
            };
            let mut details: Vec<_> = [edu.start_date.as_deref(), edu.end_date.as_deref()]
                .into_iter()
                .flatten()
                .map(str::to_owned)
                .collect();
            details.extend(edu.gpa.iter().map(|value| format!("GPA: {value}")));
            let mut evidence = Evidence::new(EvidenceCategory::Education, claim, "resume");
            if !details.is_empty() {
                evidence = evidence.with_details(details.join(" | "));
            }
            self.evidence_bank.add(evidence);
        }
        for award in &self.achievements {
            let details = [
                award.details.as_deref(),
                award.date.as_deref(),
                award.url.as_deref(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" | ");
            let mut evidence = Evidence::new(EvidenceCategory::Achievement, &award.title, "resume");
            if !details.is_empty() {
                evidence = evidence.with_details(details);
            }
            self.evidence_bank.add(evidence);
        }
        for credential in &self.credentials {
            let kind = match credential.kind {
                CredentialKind::Certification => "Certification",
                CredentialKind::Course => "Course",
            };
            let details = [
                Some(kind),
                credential.issuer.as_deref(),
                credential.date.as_deref(),
                credential.url.as_deref(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" | ");
            self.evidence_bank.add(
                Evidence::new(EvidenceCategory::Credential, &credential.name, "resume")
                    .with_details(details),
            );
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Achievement {
    pub title: String,
    pub details: Option<String>,
    pub date: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credential {
    pub name: String,
    pub kind: CredentialKind,
    pub issuer: Option<String>,
    pub date: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    Certification,
    Course,
}

/// A work experience entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Experience {
    pub title: String,
    #[serde(default)]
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
    #[serde(default)]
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
                .by_category(&EvidenceCategory::Experience)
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
