use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

#[test]
fn ingest_command_displays_extracted_text_and_source_metadata() {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ingestion/tests/fixtures/turkish.txt");
    let output = Command::new(env!("CARGO_BIN_EXE_rust-rag"))
        .arg("ingest")
        .arg(fixture)
        .output()
        .expect("CLI binary should run");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("CLI output should be UTF-8");
    assert!(stdout.contains("Document: turkish.txt"));
    assert!(stdout.contains("File type: TXT"));
    assert!(stdout.contains("SHA-256: sha256:"));
    assert!(stdout.contains("UTF-8 byte offsets:"));
    assert!(stdout.contains("İstanbul'da Türkçe"));
}

#[test]
fn models_list_is_local_and_reports_undownloaded_models() {
    let directory = TestDirectory::new();
    let output = Command::new(env!("CARGO_BIN_EXE_rust-rag"))
        .arg("--cache-dir")
        .arg(directory.0.join("models"))
        .arg("models")
        .arg("list")
        .output()
        .expect("CLI binary should run");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("CLI output should be UTF-8");
    assert!(stdout.contains("multilingual-e5-small"));
    assert!(stdout.contains("bge-m3"));
    assert!(stdout.contains("not downloaded"));
}

#[test]
fn index_reports_missing_model_without_downloading_it() {
    let directory = TestDirectory::new();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ingestion/tests/fixtures/turkish.txt");
    let output = Command::new(env!("CARGO_BIN_EXE_rust-rag"))
        .arg("--data-dir")
        .arg(directory.0.join("data"))
        .arg("--cache-dir")
        .arg(directory.0.join("models"))
        .arg("index")
        .arg(fixture)
        .output()
        .expect("CLI binary should run");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("CLI error output should be UTF-8");
    assert!(stderr.contains("models download multilingual-e5-small"));
    assert!(
        !directory
            .0
            .join("models")
            .join("multilingual-e5-small")
            .exists()
    );
}

#[test]
fn documents_list_works_without_loading_an_embedding_model() {
    let directory = TestDirectory::new();
    let output = Command::new(env!("CARGO_BIN_EXE_rust-rag"))
        .arg("--data-dir")
        .arg(directory.0.join("data"))
        .arg("documents")
        .arg("list")
        .output()
        .expect("CLI binary should run");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout)
            .expect("CLI output should be UTF-8")
            .trim(),
        "No indexed documents."
    );
}

#[test]
fn providers_list_is_local_and_does_not_show_credentials() {
    let directory = TestDirectory::new();
    let output = Command::new(env!("CARGO_BIN_EXE_rust-rag"))
        .env("RUST_RAG_DATA_DIR", directory.0.join("data"))
        .env_remove("OPENAI_API_KEY")
        .env_remove("GEMINI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_COMPATIBLE_BASE_URL")
        .arg("providers")
        .arg("list")
        .output()
        .expect("CLI binary should run");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("CLI output should be UTF-8");
    assert!(stdout.contains("ollama (local; configured)"));
    assert!(stdout.contains("openai (remote; not configured)"));
    assert!(!stdout.contains("API_KEY"));
}

#[test]
fn providers_check_fails_actionably_without_a_remote_api_key() {
    let directory = TestDirectory::new();
    let output = Command::new(env!("CARGO_BIN_EXE_rust-rag"))
        .env("RUST_RAG_DATA_DIR", directory.0.join("data"))
        .env_remove("OPENAI_API_KEY")
        .arg("providers")
        .arg("check")
        .arg("--provider")
        .arg("openai")
        .output()
        .expect("CLI binary should run");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("CLI error output should be UTF-8");
    assert!(stderr.contains("OPENAI_API_KEY"));
    assert!(!stderr.contains("Bearer"));
}

#[test]
fn ask_does_not_download_an_embedding_model_or_fall_back_to_a_remote_provider() {
    let directory = TestDirectory::new();
    let cache_dir = directory.0.join("models");
    let output = Command::new(env!("CARGO_BIN_EXE_rust-rag"))
        .env("RUST_RAG_DATA_DIR", directory.0.join("data"))
        .env("RUST_RAG_MODEL_CACHE_DIR", &cache_dir)
        .env("RUST_RAG_LLM_PROVIDER", "ollama")
        .arg("ask")
        .arg("Türkçe soru")
        .output()
        .expect("CLI binary should run");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("CLI error output should be UTF-8");
    assert!(stderr.contains("models download multilingual-e5-small"));
    assert!(!cache_dir.exists());
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Privacy notice"));
}

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let unique = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rust-rag-cli-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&path).expect("temporary test directory should be created");
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).expect("temporary test directory should be removed");
    }
}
