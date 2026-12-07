use std::pin::Pin;

use crate::{CancellationToken, LlmError};
use async_trait::async_trait;
use futures_util::Stream;
use serde::{Deserialize, Serialize};

pub type GenerationStream = Pin<Box<dyn Stream<Item = Result<String, LlmError>> + Send>>;
pub type ProviderStream = GenerationStream;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GenerationSettings {
    pub context_window: usize,
    pub max_output_tokens: usize,
    pub temperature: f32,
}

impl Default for GenerationSettings {
    fn default() -> Self {
        Self {
            context_window: 8_192,
            max_output_tokens: 512,
            temperature: 0.2,
        }
    }
}

impl GenerationSettings {
    pub fn validate(&self) -> Result<(), LlmError> {
        if self.context_window == 0 || self.max_output_tokens == 0 {
            return Err(LlmError::Configuration(
                "context window and maximum output tokens must be greater than zero".to_owned(),
            ));
        }
        if !self.temperature.is_finite() || !(0.0..=2.0).contains(&self.temperature) {
            return Err(LlmError::Configuration(
                "temperature must be finite and between 0.0 and 2.0".to_owned(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GenerationRequest {
    pub system_prompt: String,
    pub user_prompt: String,
    pub settings: GenerationSettings,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelAvailability {
    pub provider: &'static str,
    pub model: String,
    pub available: bool,
}

#[async_trait]
pub trait LlmProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn model(&self) -> &str;
    fn endpoint_is_remote(&self) -> bool;

    async fn check_availability(&self) -> Result<ModelAvailability, LlmError>;

    async fn generate_stream(
        &self,
        request: GenerationRequest,
        cancellation: CancellationToken,
    ) -> Result<GenerationStream, LlmError>;
}

pub fn cancellation_token() -> CancellationToken {
    CancellationToken::new()
}
