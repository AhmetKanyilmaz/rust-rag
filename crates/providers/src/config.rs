use std::str::FromStr;
use std::time::Duration;

use secrecy::SecretString;

use crate::{
    AnthropicProvider, GeminiProvider, LlmError, LlmProvider, OllamaProvider,
    OpenAiCompatibleProvider, OpenAiProvider,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderKind {
    Native,
    Ollama,
    OpenAi,
    Gemini,
    Anthropic,
    OpenAiCompatible,
}

impl ProviderKind {
    pub const ALL: [Self; 6] = [
        Self::Native,
        Self::Ollama,
        Self::OpenAi,
        Self::Gemini,
        Self::Anthropic,
        Self::OpenAiCompatible,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Ollama => "ollama",
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::Anthropic => "anthropic",
            Self::OpenAiCompatible => "openai-compatible",
        }
    }

    pub fn is_local(self) -> bool {
        matches!(self, Self::Native | Self::Ollama)
    }
}

impl std::fmt::Display for ProviderKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.id())
    }
}

impl FromStr for ProviderKind {
    type Err = LlmError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "native" => Ok(Self::Native),
            "ollama" => Ok(Self::Ollama),
            "openai" => Ok(Self::OpenAi),
            "gemini" => Ok(Self::Gemini),
            "anthropic" => Ok(Self::Anthropic),
            "openai-compatible" => Ok(Self::OpenAiCompatible),
            _ => Err(LlmError::Configuration(format!(
                "unknown provider '{value}'; use native, ollama, openai, gemini, anthropic, or openai-compatible"
            ))),
        }
    }
}

pub struct ProviderConfig {
    pub kind: ProviderKind,
    pub model: String,
    endpoint: String,
    api_key: Option<SecretString>,
    timeout: Duration,
}

impl ProviderConfig {
    pub fn from_values(
        kind: ProviderKind,
        model: String,
        endpoint: String,
        api_key: Option<String>,
        timeout: Duration,
    ) -> Result<Self, LlmError> {
        if kind == ProviderKind::Native {
            return Err(native_requires_configuration());
        }
        let endpoint = endpoint.trim_end_matches('/').to_owned();
        if endpoint.is_empty() {
            return Err(LlmError::Configuration(
                "provider endpoint must not be empty".to_owned(),
            ));
        }
        if model.trim().is_empty() {
            return Err(LlmError::Configuration(
                "provider model name must not be empty".to_owned(),
            ));
        }
        if timeout.is_zero() {
            return Err(LlmError::Configuration(
                "provider timeout must be greater than zero".to_owned(),
            ));
        }
        let api_key = api_key
            .filter(|value| !value.trim().is_empty())
            .map(SecretString::from);
        if let Some(provider) = match kind {
            ProviderKind::OpenAi => Some("OpenAI"),
            ProviderKind::Gemini => Some("Gemini"),
            ProviderKind::Anthropic => Some("Anthropic"),
            ProviderKind::Native | ProviderKind::Ollama | ProviderKind::OpenAiCompatible => None,
        } && api_key.is_none()
        {
            return Err(LlmError::Configuration(format!(
                "an API key is required for the {provider} provider"
            )));
        }
        Ok(Self {
            kind,
            model,
            endpoint,
            api_key,
            timeout,
        })
    }

    pub fn from_env(kind: ProviderKind, model_override: Option<&str>) -> Result<Self, LlmError> {
        let (endpoint_variable, model_variable, default_endpoint, default_model, key_variable) =
            match kind {
                ProviderKind::Native => return Err(native_requires_configuration()),
                ProviderKind::Ollama => (
                    "OLLAMA_BASE_URL",
                    "OLLAMA_MODEL",
                    "http://127.0.0.1:11434",
                    "qwen2.5:3b",
                    None,
                ),
                ProviderKind::OpenAi => (
                    "OPENAI_BASE_URL",
                    "OPENAI_MODEL",
                    "https://api.openai.com/v1",
                    "gpt-4o-mini",
                    Some("OPENAI_API_KEY"),
                ),
                ProviderKind::Gemini => (
                    "GEMINI_BASE_URL",
                    "GEMINI_MODEL",
                    "https://generativelanguage.googleapis.com/v1beta",
                    "gemini-2.5-flash",
                    Some("GEMINI_API_KEY"),
                ),
                ProviderKind::Anthropic => (
                    "ANTHROPIC_BASE_URL",
                    "ANTHROPIC_MODEL",
                    "https://api.anthropic.com",
                    "claude-3-5-haiku-latest",
                    Some("ANTHROPIC_API_KEY"),
                ),
                ProviderKind::OpenAiCompatible => (
                    "OPENAI_COMPATIBLE_BASE_URL",
                    "OPENAI_COMPATIBLE_MODEL",
                    "",
                    "",
                    Some("OPENAI_COMPATIBLE_API_KEY"),
                ),
            };
        let endpoint = std::env::var(endpoint_variable)
            .unwrap_or_else(|_| default_endpoint.to_owned())
            .trim_end_matches('/')
            .to_owned();
        if endpoint.is_empty() {
            return Err(LlmError::Configuration(format!(
                "set {endpoint_variable} to use the openai-compatible provider"
            )));
        }
        let model = model_override
            .map(str::to_owned)
            .or_else(|| std::env::var(model_variable).ok())
            .unwrap_or_else(|| default_model.to_owned());
        if model.trim().is_empty() {
            return Err(LlmError::Configuration(
                "provider model name must not be empty".to_owned(),
            ));
        }
        let api_key = key_variable.and_then(|variable| {
            std::env::var(variable)
                .ok()
                .filter(|value| !value.trim().is_empty())
                .map(SecretString::from)
        });
        if let Some(variable) = key_variable
            && api_key.is_none()
            && kind != ProviderKind::OpenAiCompatible
        {
            return Err(LlmError::Configuration(format!(
                "set {variable} in your environment; API keys are never stored by rust-rag"
            )));
        }
        let timeout = std::env::var("RUST_RAG_LLM_TIMEOUT_SECS")
            .ok()
            .map(|value| {
                value.parse::<u64>().map_err(|_| {
                    LlmError::Configuration(
                        "RUST_RAG_LLM_TIMEOUT_SECS must be a positive integer".to_owned(),
                    )
                })
            })
            .transpose()?
            .unwrap_or(120);
        if timeout == 0 {
            return Err(LlmError::Configuration(
                "RUST_RAG_LLM_TIMEOUT_SECS must be greater than zero".to_owned(),
            ));
        }
        Ok(Self {
            kind,
            model,
            endpoint,
            api_key,
            timeout: Duration::from_secs(timeout),
        })
    }

    pub fn create_provider(self) -> Result<Box<dyn LlmProvider>, LlmError> {
        match self.kind {
            ProviderKind::Native => Err(native_requires_configuration()),
            ProviderKind::Ollama => Ok(Box::new(OllamaProvider::new(
                self.endpoint,
                self.model,
                self.timeout,
            )?)),
            ProviderKind::OpenAi => Ok(Box::new(OpenAiProvider::new(
                self.endpoint,
                self.model,
                self.api_key.ok_or_else(|| {
                    LlmError::Configuration(
                        "OPENAI_API_KEY is required for the OpenAI provider".to_owned(),
                    )
                })?,
                self.timeout,
            )?)),
            ProviderKind::Gemini => Ok(Box::new(GeminiProvider::new(
                self.endpoint,
                self.model,
                self.api_key.ok_or_else(|| {
                    LlmError::Configuration(
                        "GEMINI_API_KEY is required for the Gemini provider".to_owned(),
                    )
                })?,
                self.timeout,
            )?)),
            ProviderKind::Anthropic => Ok(Box::new(AnthropicProvider::new(
                self.endpoint,
                self.model,
                self.api_key.ok_or_else(|| {
                    LlmError::Configuration(
                        "ANTHROPIC_API_KEY is required for the Anthropic provider".to_owned(),
                    )
                })?,
                self.timeout,
            )?)),
            ProviderKind::OpenAiCompatible => Ok(Box::new(OpenAiCompatibleProvider::new(
                self.endpoint,
                self.model,
                self.api_key,
                self.timeout,
            )?)),
        }
    }

    pub fn endpoint_is_remote(&self) -> bool {
        !is_loopback_endpoint(&self.endpoint)
    }

    pub fn is_configured(kind: ProviderKind) -> bool {
        if kind == ProviderKind::Ollama {
            return true;
        }
        let key = match kind {
            ProviderKind::OpenAi => "OPENAI_API_KEY",
            ProviderKind::Gemini => "GEMINI_API_KEY",
            ProviderKind::Anthropic => "ANTHROPIC_API_KEY",
            ProviderKind::OpenAiCompatible => "OPENAI_COMPATIBLE_BASE_URL",
            ProviderKind::Ollama => return true,
            ProviderKind::Native => return false,
        };
        std::env::var(key).is_ok_and(|value| !value.trim().is_empty())
    }
}

fn native_requires_configuration() -> LlmError {
    LlmError::Configuration(
        "native inference requires an explicit engine and local GGUF path".to_owned(),
    )
}

fn is_loopback_endpoint(endpoint: &str) -> bool {
    reqwest::Url::parse(endpoint)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .is_some_and(|host| matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1"))
}
