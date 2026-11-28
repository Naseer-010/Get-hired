use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::error::CoreError;

/// Type-safe approval token. Only [`ApprovalGate`] can mint this.
///
/// Functions like `send_email()` and `submit_application()` require `Approved<T>`,
/// making it a compile-time error to bypass the approval gate.
pub struct Approved<T> {
    inner: T,
    approved_at: DateTime<Utc>,
    approved_by: String,
    channel: String,
    dry_run: bool,
}

impl<T> Approved<T> {
    fn new(
        inner: T,
        approved_by: impl Into<String>,
        channel: impl Into<String>,
        dry_run: bool,
    ) -> Self {
        Self {
            inner,
            approved_at: Utc::now(),
            approved_by: approved_by.into(),
            channel: channel.into(),
            dry_run,
        }
    }

    /// Borrow the approved payload.
    pub fn inner(&self) -> &T {
        &self.inner
    }

    /// Consume the token and extract the approved payload.
    pub fn into_inner(self) -> T {
        self.inner
    }

    /// Timestamp when approval was granted.
    pub fn approved_at(&self) -> DateTime<Utc> {
        self.approved_at
    }

    /// Operator or rule that granted approval.
    pub fn approved_by(&self) -> &str {
        &self.approved_by
    }

    /// Channel through which approval occurred (e.g., "telegram", "cli", "auto_opt_in").
    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// Whether this approval was minted under dry-run mode.
    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Approved<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Approved")
            .field("inner", &self.inner)
            .field("approved_at", &self.approved_at)
            .field("approved_by", &self.approved_by)
            .field("channel", &self.channel)
            .field("dry_run", &self.dry_run)
            .finish()
    }
}

/// Proof of approval supplied to [`ApprovalGate`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ApprovalDecision {
    /// Explicit approval from a human operator (Telegram inline button or CLI).
    Human {
        approver: String,
        channel: String,
    },
    /// Automatic approval permitted only for explicitly opted-in sources.
    AutoOptIn {
        source: String,
    },
}

/// Enforces human-in-the-loop and opt-in auto-submit rules before minting [`Approved<T>`].
#[derive(Debug, Clone)]
pub struct ApprovalGate {
    paused: bool,
    dry_run: bool,
    auto_approved_sources: HashSet<String>,
}

impl ApprovalGate {
    /// Create a new approval gate with safe defaults (dry-run enabled, no auto-submit sources).
    pub fn new(dry_run: bool) -> Self {
        Self {
            paused: false,
            dry_run,
            auto_approved_sources: HashSet::new(),
        }
    }

    /// Allow auto-approval for a specific opted-in source name.
    pub fn allow_auto_source(&mut self, source: impl Into<String>) {
        self.auto_approved_sources.insert(source.into());
    }

    /// Pause or resume the gate (implements `/pause` kill switch).
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Whether the gate is currently paused.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Whether dry-run mode is active.
    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    /// Mint an [`Approved<T>`] token after verifying safety policy.
    pub fn mint<T>(&self, item: T, decision: ApprovalDecision) -> Result<Approved<T>, CoreError> {
        if self.paused {
            return Err(CoreError::Validation(
                "Approval gate is paused; resume before approving actions".to_string(),
            ));
        }

        match decision {
            ApprovalDecision::Human { approver, channel } => {
                if approver.trim().is_empty() {
                    return Err(CoreError::Validation(
                        "Approver identity cannot be empty".to_string(),
                    ));
                }
                Ok(Approved::new(item, approver, channel, self.dry_run))
            }
            ApprovalDecision::AutoOptIn { source } => {
                if !self.auto_approved_sources.contains(&source) {
                    return Err(CoreError::Validation(format!(
                        "Source '{}' is not opted in for auto-approval",
                        source
                    )));
                }
                Ok(Approved::new(
                    item,
                    format!("auto:{}", source),
                    "auto_opt_in",
                    self.dry_run,
                ))
            }
        }
    }
}
