use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::types::Id;

/// Events emitted by the pipeline at each stage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineEvent {
    pub id: Id,
    pub kind: EventKind,
    pub opportunity_id: Option<Id>,
    pub data: Option<Value>,
    pub timestamp: DateTime<Utc>,
}

impl PipelineEvent {
    /// Create a new pipeline event of the given kind.
    pub fn new(kind: EventKind) -> Self {
        Self {
            id: Id::new(),
            kind,
            opportunity_id: None,
            data: None,
            timestamp: Utc::now(),
        }
    }

    /// Associate this event with a specific opportunity.
    pub fn with_opportunity(mut self, opp_id: Id) -> Self {
        self.opportunity_id = Some(opp_id);
        self
    }

    /// Attach arbitrary JSON data to this event.
    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }
}

/// The kind of pipeline event.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    OpportunityDiscovered,
    OpportunityDeduped,
    OpportunityScored,
    OpportunityResearched,
    DraftGenerated,
    ApplicationDrafted,
    DraftApproved,
    DraftSkipped,
    DraftEdited,
    MessageSent,
    ApplicationStarted,
    ApplicationSubmitted,
    ReplyDetected,
    FollowUpScheduled,
    FollowUpSent,
    PipelinePaused,
    PipelineResumed,
    Error,
}
