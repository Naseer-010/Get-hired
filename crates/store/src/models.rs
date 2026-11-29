//! Database row types for sqlx queries.


use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct OpportunityRow {
    pub id: String,
    pub title: String,
    pub company: String,
    pub url: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    pub remote: Option<bool>,
    pub source: String,
    pub source_id: Option<String>,
    pub stage: String,
    pub score: Option<f64>,
    pub score_reasons: Option<String>,
    pub tags: Option<String>,
    pub raw_data: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct ContactRow {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub linkedin: Option<String>,
    pub twitter: Option<String>,
    pub role: Option<String>,
    pub company: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct DraftRow {
    pub id: String,
    pub opportunity_id: String,
    pub contact_id: String,
    pub channel: String,
    pub subject: Option<String>,
    pub body: String,
    pub evidence_refs: Option<String>,
    pub hook: Option<String>,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct EvidenceRow {
    pub id: String,
    pub category: String,
    pub claim: String,
    pub source: String,
    pub details: Option<String>,
    pub embedding: Option<Vec<u8>>,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct AnswerBankRow {
    pub id: String,
    pub question_pattern: String,
    pub answer: String,
    pub is_sensitive: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct AuditLogRow {
    pub id: i64,
    pub event_kind: String,
    pub opportunity_id: Option<String>,
    pub data: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct PipelineStateRow {
    pub opportunity_id: String,
    pub current_stage: String,
    pub retry_count: i32,
    pub last_error: Option<String>,
    pub next_retry_at: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct DailyStatsRow {
    pub date: String,
    pub metric: String,
    pub value: i64,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct UserProfileRow {
    pub id: String,
    pub data: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct DossierRow {
    pub opportunity_id: String,
    pub company_summary: Option<String>,
    pub founder_bios: Option<String>,
    pub recent_news: Option<String>,
    pub tech_stack: Option<String>,
    pub hook: Option<String>,
    pub raw_sources: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct FollowupRow {
    pub id: String,
    pub draft_id: String,
    pub contact_id: String,
    pub followup_number: i32,
    pub scheduled_at: String,
    pub sent_at: Option<String>,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct SentMessageRow {
    pub id: String,
    pub draft_id: String,
    pub opportunity_id: String,
    pub contact_id: String,
    pub recipient_email: String,
    pub gmail_message_id: Option<String>,
    pub gmail_thread_id: Option<String>,
    pub reply_detected: bool,
    pub reply_snippet: Option<String>,
    pub reply_detected_at: Option<String>,
    pub sent_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct ApplicationRow {
    pub id: String,
    pub opportunity_id: String,
    pub platform: String,
    pub status: String,
    pub form_data: Option<String>,
    pub screenshot_path: Option<String>,
    pub submitted_at: Option<String>,
    pub created_at: String,
}



