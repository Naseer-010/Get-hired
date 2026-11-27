use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::evidence::EvidenceBank;
use crate::types::{Id, SafetyLimits, ScoringRubric};

/// The user's complete profile, parsed from resume and other sources.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserProfile {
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
    pub skills: Vec<String>,
    pub experiences: Vec<Experience>,
    pub education: Vec<Education>,
    pub projects: Vec<Project>,
    pub preferences: JobPreferences,
    pub rubric: ScoringRubric,
    pub safety_limits: SafetyLimits,
    #[serde(skip)]
    pub evidence_bank: EvidenceBank,
    pub created_at: DateTime<Utc>,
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
    /// This populates the evidence bank with entries derived from
    /// skills, experiences, projects, and education records.
    pub fn build_evidence_bank(&mut self) {
        use crate::evidence::{Evidence, EvidenceCategory};
        self.evidence_bank = EvidenceBank::new();

        // Add skills
        for skill in &self.skills {
            self.evidence_bank.add(Evidence::new(
                EvidenceCategory::Skill,
                format!("Proficient in {}", skill),
                "profile",
            ));
        }

        // Add experiences
        for exp in &self.experiences {
            let claim = format!("{} at {}", exp.title, exp.company);
            let mut evidence = Evidence::new(EvidenceCategory::Experience, claim, "resume");
            if let Some(ref desc) = exp.description {
                evidence = evidence.with_details(desc.clone());
            }
            self.evidence_bank.add(evidence);
        }

        // Add projects
        for proj in &self.projects {
            let claim = format!("Built {}", proj.name);
            let mut evidence = Evidence::new(EvidenceCategory::Project, claim, "profile");
            if let Some(ref desc) = proj.description {
                evidence = evidence.with_details(desc.clone());
            }
            self.evidence_bank.add(evidence);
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
    pub tech_stack: Vec<String>,
    pub highlights: Vec<String>,
}

/// User's job search preferences.
#[derive(Debug, Clone, Serialize, Deserialize)]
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

impl Default for JobPreferences {
    fn default() -> Self {
        Self {
            roles: vec![],
            locations: vec![],
            remote_only: false,
            min_company_size: None,
            max_company_size: None,
            preferred_stages: vec![],
            excluded_companies: vec![],
            interests: vec![],
        }
    }
}
