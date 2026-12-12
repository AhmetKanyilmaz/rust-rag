use super::*;
use futures_util::StreamExt;

#[test]
fn model_configuration_rejects_network_and_invalid_parameters() {
    for path in [
        "https://example.invalid/model.gguf",
        "//server/share/model.gguf",
        r"\\server\share\model.gguf",
        "relative.gguf",
    ] {
        assert!(NativeModelConfig::new(path).is_err());
    }
    let path = std::env::temp_dir().join("model.gguf");
    assert!(
        NativeModelConfig::new(path)
            .unwrap()
            .with_threads(0)
            .is_err()
    );
}

#[test]
fn thinking_and_utf8_survive_token_boundaries() {
    let mut decoder = OutputDecoder::default();
    let mut answer = String::new();
    for bytes in [
        b"<thi".as_slice(),
        b"nk>private</th",
        b"ink> T\xc3",
        b"\xbcrk\xc3",
        b"\xa7e",
    ] {
        answer.push_str(&decoder.push(bytes));
    }
    answer.push_str(&decoder.finish());
    assert_eq!(answer, " Türkçe");
    assert_eq!(
        llama::qwen_suffix(true, false).unwrap(),
        "<think>\n\n</think>\n\n"
    );
    assert_eq!(llama::qwen_suffix(true, true).unwrap(), "");
    assert_eq!(llama::qwen_suffix(false, false).unwrap(), "");
    assert!(llama::qwen_suffix(false, true).is_err());
}

#[tokio::test]
async fn worker_streams_and_cancels() {
    struct Fake;
    impl EngineBackend for Fake {
        type Model = ();
        fn load(&self, _: &Path, _: &CancellationToken) -> Result<(), LlmError> {
            Ok(())
        }
        fn generate(&self, _: &(), work: &Work) -> Result<(), LlmError> {
            work.write("Türkçe".to_owned())?;
            while !work.cancel.is_cancelled() && !work.output.is_closed() {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(LlmError::Cancelled)
        }
    }
    let engine =
        NativeEngine::spawn(Fake, Duration::from_millis(10), NativeLoadGate::default()).unwrap();
    let model = TestFile::new(b"GGUF\x03\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    let provider = engine.provider(NativeModelConfig::new(&model.0).unwrap());
    let cancellation = CancellationToken::new();
    let mut stream = provider
        .generate_stream(request(), cancellation.clone())
        .await
        .unwrap();
    assert_eq!(stream.next().await.unwrap().unwrap(), "Türkçe");
    cancellation.cancel();
    assert_eq!(stream.next().await.unwrap(), Err(LlmError::Cancelled));
    assert!(stream.next().await.is_none());
}

#[tokio::test]
async fn model_cache_reuses_evicts_and_is_isolated() {
    struct Fake(mpsc::Sender<()>);
    struct Model(mpsc::Sender<()>);
    impl Drop for Model {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    impl EngineBackend for Fake {
        type Model = Model;
        fn load(&self, _: &Path, _: &CancellationToken) -> Result<Model, LlmError> {
            self.0.send(()).unwrap();
            Ok(Model(self.0.clone()))
        }
        fn generate(&self, _: &Model, work: &Work) -> Result<(), LlmError> {
            work.write("answer".to_owned())
        }
    }
    async fn generate(provider: &NativeProvider) {
        let mut stream = provider
            .generate_stream(request(), CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(stream.next().await.unwrap().unwrap(), "answer");
        assert!(stream.next().await.is_none());
    }
    let file = TestFile::new(b"GGUF\x03\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    let config = NativeModelConfig::new(&file.0).unwrap();
    let (first, first_events) = mpsc::channel();
    let engine = NativeEngine::spawn(
        Fake(first),
        Duration::from_millis(500),
        NativeLoadGate::default(),
    )
    .unwrap();
    let provider = engine.provider(config.clone());
    generate(&provider).await;
    first_events.recv_timeout(Duration::from_secs(5)).unwrap(); // first load
    generate(&provider).await;
    assert!(first_events.try_recv().is_err()); // uses the cached model
    let (second, second_events) = mpsc::channel();
    let separate = NativeEngine::spawn(
        Fake(second),
        Duration::from_secs(5),
        NativeLoadGate::default(),
    )
    .unwrap();
    generate(&separate.provider(config)).await;
    second_events.recv_timeout(Duration::from_secs(5)).unwrap(); // independent load
    first_events.recv_timeout(Duration::from_secs(5)).unwrap(); // idle drop
    generate(&provider).await;
    first_events.recv_timeout(Duration::from_secs(5)).unwrap(); // reload after eviction
}

#[tokio::test]
async fn memory_budget_rejects_before_native_load() {
    let engine = NativeEngine::new(Duration::from_secs(1)).unwrap();
    let model = TestFile::new(b"GGUF\x03\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    let provider = engine.provider(
        NativeModelConfig::new(&model.0)
            .unwrap()
            .with_memory_budget(1),
    );
    let mut stream = provider
        .generate_stream(request(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        stream.next().await.unwrap(),
        Err(LlmError::NativeOutOfMemory)
    );
}

#[tokio::test]
async fn invalid_model_is_rejected_without_loading_backend() {
    let engine = NativeEngine::new(Duration::from_secs(1)).unwrap();
    let model = TestFile::new(b"invalid");
    let provider = engine.provider(NativeModelConfig::new(&model.0).unwrap());
    assert!(!provider.endpoint_is_remote());
    assert_eq!(
        provider.check_availability().await,
        Err(LlmError::InvalidModel)
    );
    let mut stream = provider
        .generate_stream(request(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(stream.next().await.unwrap(), Err(LlmError::InvalidModel));
}

#[tokio::test]
async fn malformed_gguf_reaches_native_loader_and_returns_an_error() {
    let engine = NativeEngine::new(Duration::from_secs(1)).unwrap();
    let model = TestFile::new(b"GGUF\xff\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    let provider = engine.provider(NativeModelConfig::new(&model.0).unwrap());
    let mut stream = provider
        .generate_stream(request(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(stream.next().await.unwrap(), Err(LlmError::InvalidModel));
}

#[tokio::test]
#[ignore = "requires a local GGUF, supplied explicitly through RUST_RAG_TEST_GGUF"]
async fn local_gguf_smoke() {
    let path = std::env::var_os("RUST_RAG_TEST_GGUF").expect("set an absolute local GGUF path");
    let engine = NativeEngine::new(Duration::from_secs(2)).unwrap();
    let provider = engine.provider(NativeModelConfig::new(PathBuf::from(path)).unwrap());
    let mut stream = provider
        .generate_stream(request(), CancellationToken::new())
        .await
        .unwrap();
    let mut text = String::new();
    while let Some(piece) = stream.next().await {
        text.push_str(&piece.unwrap());
    }
    assert!(!text.trim().is_empty());
}

fn request() -> GenerationRequest {
    GenerationRequest {
        system_prompt: "Provide a short answer.".to_owned(),
        user_prompt: "Türkçe merhaba de.".to_owned(),
        settings: GenerationSettings {
            context_window: 512,
            max_output_tokens: 64,
            temperature: 0.0,
        },
    }
}

struct TestFile(PathBuf);

impl TestFile {
    fn new(bytes: &[u8]) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rust-rag-native-{}-{id}.gguf", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        Self(path)
    }
}

impl Drop for TestFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
