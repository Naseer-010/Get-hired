//! Persistent storage layer for get-hired.
//!
//! Uses SQLite via sqlx for the jobs queue, pipeline state, dedupe index,
//! audit log, evidence bank, and answer bank.

pub mod db;
pub mod models;
pub mod repos;
pub mod error;

pub use db::Database;
pub use error::StoreError;
