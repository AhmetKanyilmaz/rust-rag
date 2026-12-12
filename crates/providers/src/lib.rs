//! Local and optional external LLM provider integrations for rust-rag.

mod config;
mod error;
mod http;
#[cfg(feature = "native")]
pub mod native;
mod ollama;
mod remote;
mod types;

pub use config::{ProviderConfig, ProviderKind};
pub use error::LlmError;
pub use ollama::OllamaProvider;
pub use remote::{AnthropicProvider, GeminiProvider, OpenAiCompatibleProvider, OpenAiProvider};
pub use tokio_util::sync::CancellationToken;
pub use types::{
    GenerationRequest, GenerationSettings, GenerationStream, LlmProvider, ModelAvailability,
    ProviderStream, cancellation_token,
};
