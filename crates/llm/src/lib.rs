//! LLM provider abstraction layer for get-hired.
//!
//! Provides a trait-based interface for interacting with language models,
//! with adapters for OpenAI-compatible APIs (covers OpenRouter, Gemini, Ollama, most vendors)
//! and an Anthropic adapter. Includes a faux provider for testing.

pub mod anthropic;
pub mod config;
pub mod factory;
pub mod faux;
pub mod openai;
pub mod provider;

pub use config::*;
pub use factory::build_provider;
pub use provider::*;

pub mod gemini;
mod guard;
