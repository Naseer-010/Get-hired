use thiserror::Error;

/// Core error types for the get-hired system.
#[derive(Error, Debug)]
pub enum CoreError {
    /// An error related to user profile operations.
    #[error("Profile error: {0}")]
    Profile(String),

    /// An error related to the evidence bank.
    #[error("Evidence bank error: {0}")]
    EvidenceBank(String),

    /// A validation error (e.g., invalid input data).
    #[error("Validation error: {0}")]
    Validation(String),

    /// A serialization/deserialization error.
    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// An I/O error.
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}
