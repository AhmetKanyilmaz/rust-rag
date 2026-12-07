use std::time::Duration;

use async_trait::async_trait;
use reqwest::{Client, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::http::{
    build_client, is_local_endpoint, line_stream, parse_json_line, send, send_uncancellable,
};
use crate::{GenerationRequest, GenerationStream, LlmError, LlmProvider, ModelAvailability};

pub struct OpenAiProvider(OpenAiCompatibleProvider);
pub struct OpenAiCompatibleProvider {
    client: Client,
    endpoint: Url,
    model: String,
    api_key: Option<SecretString>,
    provider_name: &'static str,
    chat_path: &'static str,
    models_path: &'static str,
}

impl OpenAiProvider {
    pub fn new(
        endpoint: impl AsRef<str>,
        model: impl Into<String>,
        api_key: SecretString,
        timeout: Duration,
    ) -> Result<Self, LlmError> {
        Ok(Self(OpenAiCompatibleProvider::new_inner(
            endpoint,
            model,
            Some(api_key),
            timeout,
            "OpenAI",
        )?))
    }
}

impl OpenAiCompatibleProvider {
    pub fn new(
        endpoint: impl AsRef<str>,
        model: impl Into<String>,
        api_key: Option<SecretString>,
        timeout: Duration,
    ) -> Result<Self, LlmError> {
        Self::new_inner(
            endpoint,
            model,
            api_key,
            timeout,
            "OpenAI-compatible endpoint",
        )
    }

    fn new_inner(
        endpoint: impl AsRef<str>,
        model: impl Into<String>,
        api_key: Option<SecretString>,
        timeout: Duration,
        provider_name: &'static str,
    ) -> Result<Self, LlmError> {
        let endpoint = parse_endpoint(endpoint.as_ref(), provider_name)?;
        let model = model.into();
        if model.trim().is_empty() {
            return Err(LlmError::Configuration(
                "provider model name must not be empty".to_owned(),
            ));
        }
        Ok(Self {
            client: build_client(timeout)?,
            endpoint,
            model,
            api_key,
            provider_name,
            chat_path: "chat/completions",
            models_path: "models",
        })
    }

    fn endpoint_url(&self, path: &str) -> Result<Url, LlmError> {
        self.endpoint
            .join(path)
            .map_err(|_| LlmError::Configuration("provider endpoint path is invalid".to_owned()))
    }

    fn authenticated(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self.api_key.as_ref() {
            Some(key) => request.bearer_auth(key.expose_secret()),
            None => request,
        }
    }

    async fn availability(&self) -> Result<ModelAvailability, LlmError> {
        let response = send_uncancellable(
            self.provider_name,
            self.authenticated(self.client.get(self.endpoint_url(self.models_path)?)),
        )
        .await?;
        let models: OpenAiModels =
            response
                .json()
                .await
                .map_err(|_| LlmError::InvalidResponse {
                    provider: self.provider_name,
                })?;
        Ok(ModelAvailability {
            provider: if self.provider_name == "OpenAI" {
                "openai"
            } else {
                "openai-compatible"
            },
            model: self.model.clone(),
            available: models.data.iter().any(|entry| entry.id == self.model),
        })
    }

    async fn generate(
        &self,
        request: GenerationRequest,
        cancellation: CancellationToken,
    ) -> Result<GenerationStream, LlmError> {
        request.settings.validate()?;
        let payload = OpenAiRequest {
            model: &self.model,
            messages: [
                OpenAiMessage {
                    role: "system",
                    content: &request.system_prompt,
                },
                OpenAiMessage {
                    role: "user",
                    content: &request.user_prompt,
                },
            ],
            temperature: request.settings.temperature,
            max_tokens: request.settings.max_output_tokens,
            stream: true,
        };
        let response = send(
            self.provider_name,
            self.authenticated(
                self.client
                    .post(self.endpoint_url(self.chat_path)?)
                    .json(&payload),
            ),
            &cancellation,
        )
        .await?;
        let provider = self.provider_name;
        Ok(line_stream(provider, response, cancellation, move |line| {
            let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                return Ok(None);
            };
            if data == "[DONE]" {
                return Ok(None);
            }
            let event: OpenAiChunk = parse_json_line(provider, data)?;
            Ok(event
                .choices
                .into_iter()
                .filter_map(|choice| choice.delta.content)
                .next())
        }))
    }
}

#[async_trait]
impl LlmProvider for OpenAiProvider {
    fn id(&self) -> &'static str {
        "openai"
    }

    fn model(&self) -> &str {
        &self.0.model
    }

    fn endpoint_is_remote(&self) -> bool {
        !is_local_endpoint(self.0.endpoint.as_str())
    }

    async fn check_availability(&self) -> Result<ModelAvailability, LlmError> {
        self.0.availability().await
    }

    async fn generate_stream(
        &self,
        request: GenerationRequest,
        cancellation: CancellationToken,
    ) -> Result<GenerationStream, LlmError> {
        self.0.generate(request, cancellation).await
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompatibleProvider {
    fn id(&self) -> &'static str {
        "openai-compatible"
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn endpoint_is_remote(&self) -> bool {
        !is_local_endpoint(self.endpoint.as_str())
    }

    async fn check_availability(&self) -> Result<ModelAvailability, LlmError> {
        self.availability().await
    }

    async fn generate_stream(
        &self,
        request: GenerationRequest,
        cancellation: CancellationToken,
    ) -> Result<GenerationStream, LlmError> {
        self.generate(request, cancellation).await
    }
}

pub struct GeminiProvider {
    client: Client,
    endpoint: Url,
    model: String,
    api_key: SecretString,
}

impl GeminiProvider {
    pub fn new(
        endpoint: impl AsRef<str>,
        model: impl Into<String>,
        api_key: SecretString,
        timeout: Duration,
    ) -> Result<Self, LlmError> {
        let endpoint = parse_endpoint(endpoint.as_ref(), "Gemini")?;
        let model = model.into();
        if model.trim().is_empty() {
            return Err(LlmError::Configuration(
                "provider model name must not be empty".to_owned(),
            ));
        }
        Ok(Self {
            client: build_client(timeout)?,
            endpoint,
            model,
            api_key,
        })
    }

    fn model_url(&self, action: &str) -> Result<Url, LlmError> {
        let mut url = self
            .endpoint
            .join("models/")
            .map_err(|_| LlmError::Configuration("Gemini model path is invalid".to_owned()))?;
        url.path_segments_mut()
            .map_err(|_| LlmError::Configuration("Gemini model path is invalid".to_owned()))?
            .pop_if_empty()
            .push(&format!("{}:{action}", self.model));
        url.query_pairs_mut()
            .append_pair("key", self.api_key.expose_secret());
        Ok(url)
    }

    fn models_url(&self) -> Result<Url, LlmError> {
        let mut url = self
            .endpoint
            .join("models")
            .map_err(|_| LlmError::Configuration("Gemini models path is invalid".to_owned()))?;
        url.query_pairs_mut()
            .append_pair("key", self.api_key.expose_secret());
        Ok(url)
    }
}

#[async_trait]
impl LlmProvider for GeminiProvider {
    fn id(&self) -> &'static str {
        "gemini"
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn endpoint_is_remote(&self) -> bool {
        !is_local_endpoint(self.endpoint.as_str())
    }

    async fn check_availability(&self) -> Result<ModelAvailability, LlmError> {
        let response = send_uncancellable("Gemini", self.client.get(self.models_url()?)).await?;
        let models: GeminiModels = response
            .json()
            .await
            .map_err(|_| LlmError::InvalidResponse { provider: "Gemini" })?;
        let target = format!("models/{}", self.model);
        Ok(ModelAvailability {
            provider: self.id(),
            model: self.model.clone(),
            available: models.models.iter().any(|entry| entry.name == target),
        })
    }

    async fn generate_stream(
        &self,
        request: GenerationRequest,
        cancellation: CancellationToken,
    ) -> Result<GenerationStream, LlmError> {
        request.settings.validate()?;
        let payload = GeminiRequest {
            system_instruction: GeminiContent {
                parts: vec![GeminiPart {
                    text: &request.system_prompt,
                }],
            },
            contents: [GeminiContent {
                parts: vec![GeminiPart {
                    text: &request.user_prompt,
                }],
            }],
            generation_config: GeminiGenerationConfig {
                temperature: request.settings.temperature,
                max_output_tokens: request.settings.max_output_tokens,
            },
        };
        let mut url = self.model_url("streamGenerateContent")?;
        url.query_pairs_mut().append_pair("alt", "sse");
        let response = send(
            "Gemini",
            self.client.post(url).json(&payload),
            &cancellation,
        )
        .await?;
        Ok(line_stream("Gemini", response, cancellation, |line| {
            let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                return Ok(None);
            };
            let event: GeminiChunk = parse_json_line("Gemini", data)?;
            Ok(event
                .candidates
                .into_iter()
                .flat_map(|candidate| candidate.content.parts)
                .map(|part| part.text)
                .find(|text| !text.is_empty()))
        }))
    }
}

pub struct AnthropicProvider {
    client: Client,
    endpoint: Url,
    model: String,
    api_key: SecretString,
}

impl AnthropicProvider {
    pub fn new(
        endpoint: impl AsRef<str>,
        model: impl Into<String>,
        api_key: SecretString,
        timeout: Duration,
    ) -> Result<Self, LlmError> {
        let endpoint = parse_endpoint(endpoint.as_ref(), "Anthropic")?;
        let model = model.into();
        if model.trim().is_empty() {
            return Err(LlmError::Configuration(
                "provider model name must not be empty".to_owned(),
            ));
        }
        Ok(Self {
            client: build_client(timeout)?,
            endpoint,
            model,
            api_key,
        })
    }
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    fn id(&self) -> &'static str {
        "anthropic"
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn endpoint_is_remote(&self) -> bool {
        !is_local_endpoint(self.endpoint.as_str())
    }

    async fn check_availability(&self) -> Result<ModelAvailability, LlmError> {
        let url = self
            .endpoint
            .join("v1/models")
            .map_err(|_| LlmError::Configuration("Anthropic models path is invalid".to_owned()))?;
        let response = send_uncancellable(
            "Anthropic",
            self.client
                .get(url)
                .header("x-api-key", self.api_key.expose_secret())
                .header("anthropic-version", "2023-06-01"),
        )
        .await?;
        let models: AnthropicModels =
            response
                .json()
                .await
                .map_err(|_| LlmError::InvalidResponse {
                    provider: "Anthropic",
                })?;
        Ok(ModelAvailability {
            provider: self.id(),
            model: self.model.clone(),
            available: models.data.iter().any(|entry| entry.id == self.model),
        })
    }

    async fn generate_stream(
        &self,
        request: GenerationRequest,
        cancellation: CancellationToken,
    ) -> Result<GenerationStream, LlmError> {
        request.settings.validate()?;
        let url = self.endpoint.join("v1/messages").map_err(|_| {
            LlmError::Configuration("Anthropic messages path is invalid".to_owned())
        })?;
        let payload = AnthropicRequest {
            model: &self.model,
            system: &request.system_prompt,
            messages: [AnthropicMessage {
                role: "user",
                content: &request.user_prompt,
            }],
            max_tokens: request.settings.max_output_tokens,
            temperature: request.settings.temperature,
            stream: true,
        };
        let response = send(
            "Anthropic",
            self.client
                .post(url)
                .header("x-api-key", self.api_key.expose_secret())
                .header("anthropic-version", "2023-06-01")
                .json(&payload),
            &cancellation,
        )
        .await?;
        Ok(line_stream("Anthropic", response, cancellation, |line| {
            let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                return Ok(None);
            };
            if data == "[DONE]" {
                return Ok(None);
            }
            let event: AnthropicChunk = parse_json_line("Anthropic", data)?;
            if event.event_type == "error" {
                return Err(LlmError::InvalidResponse {
                    provider: "Anthropic",
                });
            }
            Ok((event.event_type == "content_block_delta")
                .then_some(event.delta.and_then(|delta| delta.text))
                .flatten())
        }))
    }
}

fn parse_endpoint(endpoint: &str, provider: &'static str) -> Result<Url, LlmError> {
    let mut url = Url::parse(endpoint)
        .map_err(|_| LlmError::Configuration(format!("{provider} endpoint is not a valid URL")))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(LlmError::Configuration(format!(
            "{provider} endpoint must be an HTTP(S) URL"
        )));
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

#[derive(Deserialize)]
struct OpenAiModels {
    data: Vec<OpenAiModel>,
}

#[derive(Deserialize)]
struct OpenAiModel {
    id: String,
}

#[derive(serde::Serialize)]
struct OpenAiRequest<'a> {
    model: &'a str,
    messages: [OpenAiMessage<'a>; 2],
    temperature: f32,
    max_tokens: usize,
    stream: bool,
}

#[derive(serde::Serialize)]
struct OpenAiMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct OpenAiChunk {
    choices: Vec<OpenAiChoice>,
}

#[derive(Deserialize)]
struct OpenAiChoice {
    delta: OpenAiDelta,
}

#[derive(Deserialize)]
struct OpenAiDelta {
    content: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiRequest<'a> {
    system_instruction: GeminiContent<'a>,
    contents: [GeminiContent<'a>; 1],
    generation_config: GeminiGenerationConfig,
}

#[derive(serde::Serialize)]
struct GeminiContent<'a> {
    parts: Vec<GeminiPart<'a>>,
}

#[derive(serde::Serialize)]
struct GeminiPart<'a> {
    text: &'a str,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct GeminiGenerationConfig {
    temperature: f32,
    max_output_tokens: usize,
}

#[derive(Deserialize)]
struct GeminiModels {
    models: Vec<GeminiModel>,
}

#[derive(Deserialize)]
struct GeminiModel {
    name: String,
}

#[derive(Deserialize)]
struct GeminiChunk {
    candidates: Vec<GeminiCandidate>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    content: GeminiResponseContent,
}

#[derive(Deserialize)]
struct GeminiResponseContent {
    parts: Vec<GeminiResponsePart>,
}

#[derive(Deserialize)]
struct GeminiResponsePart {
    text: String,
}

#[derive(serde::Serialize)]
struct AnthropicRequest<'a> {
    model: &'a str,
    system: &'a str,
    messages: [AnthropicMessage<'a>; 1],
    max_tokens: usize,
    temperature: f32,
    stream: bool,
}

#[derive(serde::Serialize)]
struct AnthropicMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct AnthropicModels {
    data: Vec<AnthropicModel>,
}

#[derive(Deserialize)]
struct AnthropicModel {
    id: String,
}

#[derive(Deserialize)]
struct AnthropicChunk {
    #[serde(rename = "type")]
    event_type: String,
    delta: Option<AnthropicDelta>,
}

#[derive(Deserialize)]
struct AnthropicDelta {
    text: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_endpoint_rejects_non_http_schemes() {
        assert!(parse_endpoint("file:///tmp/api", "test").is_err());
        assert!(parse_endpoint("http://127.0.0.1:8080/v1", "test").is_ok());
    }
}
