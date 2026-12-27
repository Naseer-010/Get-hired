//! Automated ATS job application form-filling and type-safe submission (`get-hired-apply`).
//!
//! Supports Greenhouse, Lever, Ashby, and Workable via a single-instance Node.js Playwright sidecar
//! (plus `MockBrowserDriver` for deterministic tests and `--faux` runs).

pub mod adapters;
pub mod browser;
pub mod questions;
pub mod submitter;

pub use adapters::{
    apply_form_url, select_adapter, AshbyAdapter, AtsAdapter, FillPlan, GreenhouseAdapter,
    LeverAdapter, WorkableAdapter,
};
pub use browser::{
    BrowserDriver, FillAction, FillKind, FillOutcome, FormFieldSnapshot, MockBrowserDriver,
    PageSnapshot, PlaywrightSidecar, SubmitOutcome,
};
pub use questions::{is_sensitive_question, resolve_form_fields, FieldResolution, MissingQuestion};
pub use submitter::{submit_application, SubmitRequest};
