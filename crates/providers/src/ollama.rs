use std::time::Duration;

use async_trait::async_trait;
use reqwest::Url;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::http::{
    build_client, is_local_endpoint, line_stream, parse_json_line, send, send_uncancellable,
};
use crate::{GenerationRequest, GenerationStream, LlmError, LlmProvider, ModelAvailability};

pub struct OllamaProvider {
    client: reqwest::Client,
    endpoint: Url,
    model: String,
}

impl OllamaProvider {
    pub fn new(
        endpoint: impl AsRef<str>,
        model: impl Into<String>,
        timeout: Duration,
    ) -> Result<Self, LlmError> {
        let endpoint = parse_endpoint(endpoint.as_ref())?;
        let model = model.into();
        if model.trim().is_empty() {
            return Err(LlmError::Configuration(
                "Ollama model name must not be empty".to_owned(),
            ));
        }
        Ok(Self {
            client: build_client(timeout)?,
            endpoint,
            model,
        })
    }

    fn api_url(&self, path: &str) -> Result<Url, LlmError> {
        self.endpoint
            .join(path)
            .map_err(|_| LlmError::Configuration("Ollama endpoint path is invalid".to_owned()))
    }

    pub async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let response =
            send_uncancellable("Ollama", self.client.get(self.api_url("api/tags")?)).await?;
        let models: OllamaTags = response
            .json()
            .await
            .map_err(|_| LlmError::InvalidResponse { provider: "Ollama" })?;
        let mut names: Vec<_> = models
            .models
            .into_iter()
            .flat_map(|entry| [Some(entry.name), entry.model])
            .flatten()
            .filter(|name| !name.trim().is_empty())
            .collect();
        names.sort();
        names.dedup();
        Ok(names)
    }
}

#[async_trait]
impl LlmProvider for OllamaProvider {
    fn id(&self) -> &'static str {
        "ollama"
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn endpoint_is_remote(&self) -> bool {
        !is_local_endpoint(self.endpoint.as_str())
    }

    async fn check_availability(&self) -> Result<ModelAvailability, LlmError> {
        let available = self
            .list_models()
            .await?
            .iter()
            .any(|model| model == &self.model);
        Ok(ModelAvailability {
            provider: self.id(),
            model: self.model.clone(),
            available,
        })
    }

    async fn generate_stream(
        &self,
        request: GenerationRequest,
        cancellation: CancellationToken,
    ) -> Result<GenerationStream, LlmError> {
        request.settings.validate()?;
        let payload = OllamaRequest {
            model: &self.model,
            prompt: &request.user_prompt,
            system: &request.system_prompt,
            stream: true,
            think: false,
            options: OllamaOptions {
                num_ctx: request.settings.context_window,
                num_predict: request.settings.max_output_tokens,
                temperature: request.settings.temperature,
            },
        };
        let response = send(
            "Ollama",
            self.client
                .post(self.api_url("api/generate")?)
                .json(&payload),
            &cancellation,
        )
        .await?;
        Ok(line_stream("Ollama", response, cancellation, |line| {
            if line.trim().is_empty() {
                return Ok(None);
            }
            let event: OllamaChunk = parse_json_line("Ollama", line)?;
            Ok((!event.response.is_empty()).then_some(event.response))
        }))
    }
}

fn parse_endpoint(endpoint: &str) -> Result<Url, LlmError> {
    let mut url = Url::parse(endpoint)
        .map_err(|_| LlmError::Configuration("OLLAMA_BASE_URL is not a valid URL".to_owned()))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(LlmError::Configuration(
            "Ollama endpoint must be an HTTP(S) URL".to_owned(),
        ));
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

#[derive(Deserialize)]
struct OllamaTags {
    models: Vec<OllamaModel>,
}

#[derive(Deserialize)]
struct OllamaModel {
    name: String,
    model: Option<String>,
}

#[derive(Deserialize)]
struct OllamaChunk {
    response: String,
}

#[derive(serde::Serialize)]
struct OllamaRequest<'a> {
    model: &'a str,
    prompt: &'a str,
    system: &'a str,
    stream: bool,
    think: bool,
    options: OllamaOptions,
}

#[derive(serde::Serialize)]
struct OllamaOptions {
    num_ctx: usize,
    num_predict: usize,
    temperature: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_http_ollama_endpoints() {
        assert!(parse_endpoint("file:///tmp/ollama").is_err());
        assert!(parse_endpoint("http://127.0.0.1:11434").is_ok());
    }
}
