use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

/// Unique identifier for opportunities, contacts, etc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Id(pub Uuid);

impl Id {
    /// Generate a new random identifier.
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for Id {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The stage/status of an opportunity in the pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpportunityStage {
    Discovered,
    Deduped,
    Scored,
    Researched,
    Drafted,
    PendingApproval,
    Approved,
    Acted,
    Tracking,
    FollowUp,
    Completed,
    Skipped,
    Failed,
}

impl OpportunityStage {
    /// Return the canonical snake_case identifier used in storage.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Deduped => "deduped",
            Self::Scored => "scored",
            Self::Researched => "researched",
            Self::Drafted => "drafted",
            Self::PendingApproval => "pending_approval",
            Self::Approved => "approved",
            Self::Acted => "acted",
            Self::Tracking => "tracking",
            Self::FollowUp => "follow_up",
            Self::Completed => "completed",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
}

impl fmt::Display for OpportunityStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Discovered => write!(f, "Discovered"),
            Self::Deduped => write!(f, "Deduped"),
            Self::Scored => write!(f, "Scored"),
            Self::Researched => write!(f, "Researched"),
            Self::Drafted => write!(f, "Drafted"),
            Self::PendingApproval => write!(f, "Pending Approval"),
            Self::Approved => write!(f, "Approved"),
            Self::Acted => write!(f, "Acted"),
            Self::Tracking => write!(f, "Tracking"),
            Self::FollowUp => write!(f, "Follow Up"),
            Self::Completed => write!(f, "Completed"),
            Self::Skipped => write!(f, "Skipped"),
            Self::Failed => write!(f, "Failed"),
        }
    }
}

/// Source where the opportunity was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    YcDirectory,
    HackerNews,
    Greenhouse,
    Lever,
    Ashby,
    Workable,
    FundingNews,
    ProductHunt,
    GitHub,
    Manual,
    Custom(String),
}

impl SourceKind {
    /// Return the canonical snake_case identifier used in storage.
    pub fn as_str(&self) -> String {
        match self {
            Self::YcDirectory => "yc_directory".to_string(),
            Self::HackerNews => "hacker_news".to_string(),
            Self::Greenhouse => "greenhouse".to_string(),
            Self::Lever => "lever".to_string(),
            Self::Ashby => "ashby".to_string(),
            Self::Workable => "workable".to_string(),
            Self::FundingNews => "funding_news".to_string(),
            Self::ProductHunt => "product_hunt".to_string(),
            Self::GitHub => "github".to_string(),
            Self::Manual => "manual".to_string(),
            Self::Custom(s) => format!("custom:{}", s),
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::YcDirectory => write!(f, "YC Directory"),
            Self::HackerNews => write!(f, "Hacker News"),
            Self::Greenhouse => write!(f, "Greenhouse"),
            Self::Lever => write!(f, "Lever"),
            Self::Ashby => write!(f, "Ashby"),
            Self::Workable => write!(f, "Workable"),
            Self::FundingNews => write!(f, "Funding News"),
            Self::ProductHunt => write!(f, "Product Hunt"),
            Self::GitHub => write!(f, "GitHub"),
            Self::Manual => write!(f, "Manual"),
            Self::Custom(s) => write!(f, "Custom({})", s),
        }
    }
}

/// A job opportunity or startup to reach out to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Opportunity {
    #[serde(default)]
    pub id: Id,
    pub title: String,
    pub company: String,
    pub url: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    pub remote: Option<bool>,
    pub source: SourceKind,
    pub source_id: Option<String>,
    #[serde(default = "default_stage")]
    pub stage: OpportunityStage,
    pub score: Option<f64>,
    #[serde(default)]
    pub score_reasons: Vec<String>,
    #[serde(default)]
    pub contacts: Vec<Contact>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub raw_data: Option<serde_json::Value>,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
    #[serde(default = "Utc::now")]
    pub updated_at: DateTime<Utc>,
}

fn default_stage() -> OpportunityStage {
    OpportunityStage::Discovered
}

impl Opportunity {
    /// Create a new opportunity in the `Discovered` stage.
    pub fn new(title: impl Into<String>, company: impl Into<String>, source: SourceKind) -> Self {
        let now = Utc::now();
        Self {
            id: Id::new(),
            title: title.into(),
            company: company.into(),
            url: None,
            description: None,
            location: None,
            remote: None,
            source,
            source_id: None,
            stage: OpportunityStage::Discovered,
            score: None,
            score_reasons: vec![],
            contacts: vec![],
            tags: vec![],
            raw_data: None,
            created_at: now,
            updated_at: now,
        }
    }
}

/// A contact person (founder, recruiter, hiring manager).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Contact {
    #[serde(default)]
    pub id: Id,
    pub name: String,
    pub email: Option<String>,
    pub linkedin: Option<String>,
    pub twitter: Option<String>,
    pub role: Option<String>,
    pub company: Option<String>,
    pub notes: Option<String>,
}

impl Contact {
    /// Create a new contact with just a name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Id::new(),
            name: name.into(),
            email: None,
            linkedin: None,
            twitter: None,
            role: None,
            company: None,
            notes: None,
        }
    }
}

/// A drafted message (email, DM, etc.).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    #[serde(default)]
    pub id: Id,
    pub opportunity_id: Id,
    pub contact_id: Id,
    pub channel: MessageChannel,
    pub subject: Option<String>,
    pub body: String,
    #[serde(default)]
    pub evidence_refs: Vec<Id>,
    pub hook: Option<String>,
    #[serde(default = "default_draft_status")]
    pub status: DraftStatus,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
}

fn default_draft_status() -> DraftStatus {
    DraftStatus::Generated
}

impl Draft {
    /// Short content revision fits Telegram's 64-byte callback limit.
    pub fn review_token(&self) -> String {
        use sha2::{Digest, Sha256};
        let data = serde_json::to_vec(&(
            self.contact_id,
            self.channel,
            &self.subject,
            &self.body,
            &self.evidence_refs,
        ))
        .expect("draft serializes");
        format!("{:x}", Sha256::digest(data))[..16].to_string()
    }

    /// Bind a Telegram card to the exact draft revision and delivery mode it displays.
    pub fn review_card_token(&self, dry_run: bool) -> String {
        format!("{}{}", self.review_token(), if dry_run { "d" } else { "l" })
    }
}

/// Status of a drafted message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftStatus {
    Generated,
    PendingApproval,
    Approved,
    Sent,
    Edited,
    Skipped,
}

impl DraftStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Generated => "generated",
            Self::PendingApproval => "pending_approval",
            Self::Approved => "approved",
            Self::Sent => "sent",
            Self::Edited => "edited",
            Self::Skipped => "skipped",
        }
    }
}

/// Communication channel for outreach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageChannel {
    Email,
    LinkedIn,
    Twitter,
    Telegram,
    Custom,
}

impl MessageChannel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::LinkedIn => "linkedin",
            Self::Twitter => "twitter",
            Self::Telegram => "telegram",
            Self::Custom => "custom",
        }
    }
}

impl fmt::Display for MessageChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Email => write!(f, "Email"),
            Self::LinkedIn => write!(f, "LinkedIn"),
            Self::Twitter => write!(f, "Twitter"),
            Self::Telegram => write!(f, "Telegram"),
            Self::Custom => write!(f, "Custom"),
        }
    }
}

/// A job application record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Application {
    #[serde(default)]
    pub id: Id,
    pub opportunity_id: Id,
    pub platform: SourceKind,
    #[serde(default = "default_app_status")]
    pub status: ApplicationStatus,
    pub form_data: Option<serde_json::Value>,
    pub screenshot_path: Option<String>,
    pub submitted_at: Option<DateTime<Utc>>,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
}

fn default_app_status() -> ApplicationStatus {
    ApplicationStatus::Filling
}

/// Status of a job application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationStatus {
    Filling,
    PendingApproval,
    Approved,
    Submitted,
    Failed,
    Skipped,
}

impl ApplicationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Filling => "filling",
            Self::PendingApproval => "pending_approval",
            Self::Approved => "approved",
            Self::Submitted => "submitted",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

/// A dossier / research report about a company.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dossier {
    pub opportunity_id: Id,
    pub company_summary: Option<String>,
    #[serde(default)]
    pub founder_bios: Vec<String>,
    #[serde(default)]
    pub recent_news: Vec<String>,
    #[serde(default)]
    pub tech_stack: Vec<String>,
    pub hook: Option<String>,
    #[serde(default)]
    pub raw_sources: Vec<String>,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
}

/// Configuration for daily caps and safety limits.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SafetyLimits {
    pub daily_email_cap: u32,
    pub daily_application_cap: u32,
    pub min_score_threshold: f64,
    pub max_followups: u32,
    pub followup_interval_days: u32,
    pub dry_run: bool,
    pub auto_submit: bool,
}

impl Default for SafetyLimits {
    fn default() -> Self {
        Self {
            daily_email_cap: 15,
            daily_application_cap: 10,
            min_score_threshold: 0.7,
            max_followups: 2,
            followup_interval_days: 5,
            dry_run: true, // Safe default
            auto_submit: false,
        }
    }
}

/// Answer bank entry for application questions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnswerBankEntry {
    #[serde(default)]
    pub id: Id,
    pub question_pattern: String,
    pub answer: String,
    #[serde(default)]
    pub is_sensitive: bool,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
}

/// Scoring rubric for evaluating opportunities.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScoringRubric {
    pub skills_weight: f64,
    pub stage_weight: f64,
    pub role_weight: f64,
    pub location_weight: f64,
    pub interest_weight: f64,
    pub preferred_roles: Vec<String>,
    pub preferred_locations: Vec<String>,
    pub preferred_stages: Vec<String>,
    pub required_skills: Vec<String>,
    pub bonus_skills: Vec<String>,
}

impl Default for ScoringRubric {
    fn default() -> Self {
        Self {
            skills_weight: 0.3,
            stage_weight: 0.15,
            role_weight: 0.25,
            location_weight: 0.15,
            interest_weight: 0.15,
            preferred_roles: vec![],
            preferred_locations: vec![],
            preferred_stages: vec![],
            required_skills: vec![],
            bonus_skills: vec![],
        }
    }
}
