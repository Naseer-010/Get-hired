//! LLM provider abstraction layer for get-hired.
//!
//! Provides a trait-based interface for interacting with language models,
//! with adapters for OpenAI-compatible APIs (covers OpenRouter, Ollama, most vendors)
//! and an Anthropic adapter. Includes a faux provider for testing.

pub mod provider;
pub mod openai;
pub mod anthropic;
pub mod faux;
pub mod config;

pub use provider::*;
pub use config::*;
