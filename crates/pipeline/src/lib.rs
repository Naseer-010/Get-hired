//! Durable pipeline engine and cron scheduler for `get-hired`.
//!
//! Orchestrates:
//! `Discover -> Dedupe -> Score -> Research (Dossier) -> Daily Digest`
//! backed by SQLite `pipeline_state` for crash-resume and retry backoff.

pub mod engine;
pub mod mcp_backend;
pub mod scheduler;

pub use engine::{Pipeline, PipelineReport, RunOptions};
pub use mcp_backend::DatabaseMcpBackend;
pub use scheduler::{start_scheduler, ScheduleConfig};
