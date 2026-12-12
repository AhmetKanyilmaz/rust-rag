use std::time::Duration;

use futures_util::StreamExt;
use rust_rag_providers::{
    AnthropicProvider, GeminiProvider, GenerationRequest, GenerationSettings, LlmError,
    LlmProvider, OllamaProvider, OpenAiCompatibleProvider, OpenAiProvider, cancellation_token,
};
use secrecy::SecretString;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn mock_server(
    status: &str,
    content_type: &str,
    body: &'static str,
) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("mock server should bind");
    let address = listener.local_addr().expect("mock address should exist");
    let status = status.to_owned();
    let content_type = content_type.to_owned();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("request should arrive");
        let mut request = Vec::new();
        let mut buffer = [0; 1024];
        loop {
            if let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let content_length = headers
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if request.len() >= header_end + 4 + content_length {
                    break;
                }
            }
            let count = socket
                .read(&mut buffer)
                .await
                .expect("request should be readable");
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
        }
        let body_bytes = body.as_bytes();
        let response = format!(
            "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body_bytes.len()
        );
        socket
            .write_all(response.as_bytes())
            .await
            .expect("headers should write");
        socket
            .write_all(body_bytes)
            .await
            .expect("body should write");
        String::from_utf8_lossy(&request).into_owned()
    });
    (format!("http://{address}/v1"), task)
}

#[tokio::test]
async fn remote_http_errors_never_expose_the_api_key() {
    let (endpoint, server) = mock_server(
        "401 Unauthorized",
        "application/json",
        r#"{"error":"rejected do-not-log-this-key"}"#,
    )
    .await;
    let provider = OpenAiProvider::new(
        endpoint,
        "test-model",
        SecretString::from("do-not-log-this-key".to_owned()),
        Duration::from_secs(3),
    )
    .expect("provider should initialize");

    let error = provider
        .check_availability()
        .await
        .expect_err("unauthorized request should fail");
    let request = server.await.expect("mock server should finish");
    let message = error.to_string();
    assert!(matches!(
        error,
        LlmError::HttpStatus {
            status: 401,
            provider: "OpenAI"
        }
    ));
    assert!(!message.contains("do-not-log-this-key"));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer do-not-log-this-key")
    );
}

#[tokio::test]
async fn openai_compatible_provider_streams_sse_text() {
    let (endpoint, server) = mock_server(
        "200 OK",
        "text/event-stream",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Merhaba\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\" dünya\"}}]}\n\ndata: [DONE]\n\n",
    )
    .await;
    let provider =
        OpenAiCompatibleProvider::new(endpoint, "mock-model", None, Duration::from_secs(3))
            .expect("provider should initialize");
    let request = GenerationRequest {
        system_prompt: "Grounded system".to_owned(),
        user_prompt: "Evidence and question".to_owned(),
        settings: GenerationSettings::default(),
    };
    let mut stream = provider
        .generate_stream(request, cancellation_token())
        .await
        .expect("generation request should start");
    let mut output = String::new();
    while let Some(chunk) = stream.next().await {
        output.push_str(&chunk.expect("stream chunk should parse"));
    }

    let request = server.await.expect("mock server should finish");
    assert_eq!(output, "Merhaba dünya");
    assert!(request.starts_with("POST /v1/chat/completions "));
}

#[tokio::test]
async fn ollama_checks_selected_model_availability_without_downloading() {
    let (endpoint, server) = mock_server(
        "200 OK",
        "application/json",
        r#"{"models":[{"name":"qwen2.5:3b","model":"qwen2.5:3b"}]}"#,
    )
    .await;
    let provider = OllamaProvider::new(endpoint, "qwen2.5:3b", Duration::from_secs(3))
        .expect("Ollama provider should initialize");

    let availability = provider
        .check_availability()
        .await
        .expect("tags request should succeed");
    let request = server.await.expect("mock server should finish");
    assert!(availability.available);
    assert!(request.starts_with("GET /v1/api/tags "));
}

#[tokio::test]
async fn ollama_lists_installed_models() {
    let (endpoint, server) = mock_server(
        "200 OK",
        "application/json",
        r#"{"models":[{"name":"qwen:latest","model":"qwen:latest"},{"name":"qwen:latest","model":"qwen:latest"}]}"#,
    )
    .await;
    let provider = OllamaProvider::new(endpoint, "qwen:latest", Duration::from_secs(3))
        .expect("Ollama provider should initialize");

    let models = provider
        .list_models()
        .await
        .expect("tags response should be parsed");
    let request = server.await.expect("mock server should finish");
    assert_eq!(models, ["qwen:latest"]);
    assert!(request.starts_with("GET /v1/api/tags "));
}

#[tokio::test]
async fn ollama_streams_ndjson_generation() {
    let (endpoint, server) = mock_server(
        "200 OK",
        "application/x-ndjson",
        "{\"thinking\":\"private reasoning\",\"response\":\"Local answer\",\"done\":false}\n",
    )
    .await;
    let provider = OllamaProvider::new(endpoint, "small-model", Duration::from_secs(3))
        .expect("Ollama provider should initialize");
    let mut stream = provider
        .generate_stream(
            GenerationRequest {
                system_prompt: "Grounded".to_owned(),
                user_prompt: "question and evidence".to_owned(),
                settings: GenerationSettings::default(),
            },
            cancellation_token(),
        )
        .await
        .expect("Ollama request should start");
    let mut output = String::new();
    while let Some(chunk) = stream.next().await {
        output.push_str(&chunk.expect("Ollama chunk should parse"));
    }

    let request = server.await.expect("mock server should finish");
    assert_eq!(output, "Local answer");
    assert!(request.starts_with("POST /v1/api/generate "));
    let payload: serde_json::Value = serde_json::from_str(
        request
            .split_once("\r\n\r\n")
            .expect("request should contain a JSON body")
            .1,
    )
    .expect("Ollama request body should be valid JSON");
    assert_eq!(payload["think"], false);
}

#[tokio::test]
async fn gemini_streams_sse_candidate_text() {
    let (endpoint, server) = mock_server(
        "200 OK",
        "text/event-stream",
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Merhaba\"}]}}]}\n\n",
    )
    .await;
    let provider = GeminiProvider::new(
        endpoint,
        "gemini-test",
        SecretString::from("gemini-test-key".to_owned()),
        Duration::from_secs(3),
    )
    .expect("Gemini provider should initialize");
    let mut stream = provider
        .generate_stream(
            GenerationRequest {
                system_prompt: "Grounded".to_owned(),
                user_prompt: "question and evidence".to_owned(),
                settings: GenerationSettings::default(),
            },
            cancellation_token(),
        )
        .await
        .expect("Gemini request should start");
    let mut output = String::new();
    while let Some(chunk) = stream.next().await {
        output.push_str(&chunk.expect("Gemini chunk should parse"));
    }

    let request = server.await.expect("mock server should finish");
    assert_eq!(output, "Merhaba");
    assert!(
        request.starts_with("POST /v1/models/gemini-test"),
        "unexpected mock request"
    );
    assert!(request.contains("key=gemini-test-key"));
}

#[tokio::test]
async fn anthropic_streams_message_delta_text() {
    let (endpoint, server) = mock_server(
        "200 OK",
        "text/event-stream",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\n\n",
    )
    .await;
    let endpoint = endpoint.trim_end_matches("/v1");
    let provider = AnthropicProvider::new(
        endpoint,
        "claude-test",
        SecretString::from("anthropic-test-key".to_owned()),
        Duration::from_secs(3),
    )
    .expect("Anthropic provider should initialize");
    let mut stream = provider
        .generate_stream(
            GenerationRequest {
                system_prompt: "Grounded".to_owned(),
                user_prompt: "question and evidence".to_owned(),
                settings: GenerationSettings::default(),
            },
            cancellation_token(),
        )
        .await
        .expect("Anthropic request should start");
    let mut output = String::new();
    while let Some(chunk) = stream.next().await {
        output.push_str(&chunk.expect("Anthropic chunk should parse"));
    }

    let request = server.await.expect("mock server should finish");
    assert_eq!(output, "Hello");
    assert!(request.starts_with("POST /v1/messages "));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("x-api-key: anthropic-test-key")
    );
}

#[tokio::test]
async fn anthropic_stream_errors_are_reported_without_echoing_provider_payloads() {
    let (endpoint, server) = mock_server(
        "200 OK",
        "text/event-stream",
        "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"authentication_error\",\"message\":\"sensitive-provider-detail\"}}\n\n",
    )
    .await;
    let endpoint = endpoint.trim_end_matches("/v1");
    let provider = AnthropicProvider::new(
        endpoint,
        "claude-test",
        SecretString::from("anthropic-test-key".to_owned()),
        Duration::from_secs(3),
    )
    .expect("Anthropic provider should initialize");
    let mut stream = provider
        .generate_stream(
            GenerationRequest {
                system_prompt: "Grounded".to_owned(),
                user_prompt: "question".to_owned(),
                settings: GenerationSettings::default(),
            },
            cancellation_token(),
        )
        .await
        .expect("HTTP stream should open");
    let error = stream
        .next()
        .await
        .expect("error event should reach caller")
        .expect_err("provider error event must fail generation");
    let request = server.await.expect("mock server should finish");

    assert!(matches!(
        error,
        LlmError::InvalidResponse {
            provider: "Anthropic"
        }
    ));
    assert!(!error.to_string().contains("sensitive-provider-detail"));
    assert!(request.starts_with("POST /v1/messages "));
}

#[tokio::test]
async fn cancellation_interrupts_an_in_flight_http_request() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("mock server should bind");
    let address = listener.local_addr().expect("mock address should exist");
    let server = tokio::spawn(async move {
        let (_socket, _) = listener.accept().await.expect("request should arrive");
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let provider = OpenAiCompatibleProvider::new(
        format!("http://{address}/v1"),
        "mock-model",
        None,
        Duration::from_secs(5),
    )
    .expect("provider should initialize");
    let cancellation = cancellation_token();
    let request = GenerationRequest {
        system_prompt: "system".to_owned(),
        user_prompt: "question".to_owned(),
        settings: GenerationSettings::default(),
    };
    let cancel = cancellation.clone();
    let cancel_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        cancel.cancel();
    });
    let result = provider.generate_stream(request, cancellation).await;
    cancel_task.await.expect("cancellation task should finish");
    server.abort();
    assert!(matches!(result, Err(LlmError::Cancelled)));
}

#[tokio::test]
async fn provider_timeouts_are_distinct_from_connection_errors() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("mock server should bind");
    let address = listener.local_addr().expect("mock address should exist");
    let server = tokio::spawn(async move {
        let (_socket, _) = listener.accept().await.expect("request should arrive");
        tokio::time::sleep(Duration::from_millis(250)).await;
    });
    let provider = OpenAiCompatibleProvider::new(
        format!("http://{address}/v1"),
        "mock-model",
        None,
        Duration::from_millis(40),
    )
    .expect("provider should initialize");

    let result = provider.check_availability().await;
    server.abort();
    assert!(matches!(
        result,
        Err(LlmError::Timeout {
            provider: "OpenAI-compatible endpoint"
        })
    ));

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("mock socket should bind");
    let address = listener.local_addr().expect("mock address should exist");
    // Close an established connection without an HTTP response. A refused
    // TCP connection can take longer than the HTTP timeout on Windows.
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("request should arrive");
        socket
            .read_exact(&mut [0])
            .await
            .expect("request should start");
    });
    let provider = OpenAiCompatibleProvider::new(
        format!("http://{address}/v1"),
        "mock-model",
        None,
        Duration::from_secs(2),
    )
    .expect("provider should initialize");
    assert!(matches!(
        provider.check_availability().await,
        Err(LlmError::Connection {
            provider: "OpenAI-compatible endpoint"
        })
    ));
    server.await.expect("connection mock should finish");
}
