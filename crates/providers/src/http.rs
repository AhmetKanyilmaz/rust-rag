use std::time::Duration;

use futures_util::StreamExt;
use reqwest::{Client, Response};
use tokio_util::sync::CancellationToken;

use crate::{GenerationStream, LlmError};

pub(crate) fn build_client(timeout: Duration) -> Result<Client, LlmError> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10).min(timeout))
        .timeout(timeout)
        .build()
        .map_err(|_| LlmError::Configuration("could not initialize the HTTP client".to_owned()))
}

pub(crate) async fn send(
    provider: &'static str,
    request: reqwest::RequestBuilder,
    cancellation: &CancellationToken,
) -> Result<Response, LlmError> {
    let response = tokio::select! {
        biased;
        _ = cancellation.cancelled() => return Err(LlmError::Cancelled),
        response = request.send() => response.map_err(|error| map_request_error(provider, &error))?,
    };
    checked_response(provider, response)
}

pub(crate) async fn send_uncancellable(
    provider: &'static str,
    request: reqwest::RequestBuilder,
) -> Result<Response, LlmError> {
    let response = request
        .send()
        .await
        .map_err(|error| map_request_error(provider, &error))?;
    checked_response(provider, response)
}

fn checked_response(provider: &'static str, response: Response) -> Result<Response, LlmError> {
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(LlmError::HttpStatus {
            provider,
            status: response.status().as_u16(),
        })
    }
}

pub(crate) fn map_request_error(provider: &'static str, error: &reqwest::Error) -> LlmError {
    if error.is_timeout() {
        LlmError::Timeout { provider }
    } else {
        LlmError::Connection { provider }
    }
}

pub(crate) fn line_stream<F>(
    provider: &'static str,
    response: Response,
    cancellation: CancellationToken,
    mut parse_line: F,
) -> GenerationStream
where
    F: FnMut(&str) -> Result<Option<String>, LlmError> + Send + 'static,
{
    Box::pin(async_stream::try_stream! {
        let mut bytes = response.bytes_stream();
        let mut buffer = Vec::new();

        'reading: loop {
            let next = tokio::select! {
                biased;
                _ = cancellation.cancelled() => None,
                next = bytes.next() => next,
            };
            if cancellation.is_cancelled() {
                Err(LlmError::Cancelled)?;
            }
            let Some(next) = next else {
                break;
            };
            let next = next.map_err(|error| map_request_error(provider, &error))?;
            buffer.extend_from_slice(&next);

            while let Some(newline) = buffer.iter().position(|byte| *byte == b'\n') {
                let mut line = buffer.drain(..=newline).collect::<Vec<_>>();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                let line = std::str::from_utf8(&line)
                    .map_err(|_| LlmError::InvalidResponse { provider })?;
                if line.trim() == "data: [DONE]" {
                    break 'reading;
                }
                if let Some(text) = parse_line(line)? {
                    yield text;
                }
            }
        }

        if !buffer.is_empty() {
            if buffer.last() == Some(&b'\r') {
                buffer.pop();
            }
            let line = std::str::from_utf8(&buffer)
                .map_err(|_| LlmError::InvalidResponse { provider })?;
            if let Some(text) = parse_line(line)? {
                yield text;
            }
        }
    })
}

pub(crate) fn parse_json_line<T: serde::de::DeserializeOwned>(
    provider: &'static str,
    line: &str,
) -> Result<T, LlmError> {
    serde_json::from_str(line).map_err(|_| LlmError::InvalidResponse { provider })
}

pub(crate) fn is_local_endpoint(endpoint: &str) -> bool {
    reqwest::Url::parse(endpoint)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .is_some_and(|host| matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1"))
}
