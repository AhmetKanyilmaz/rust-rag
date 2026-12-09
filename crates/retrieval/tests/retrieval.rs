use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::Connection;
use rust_rag_ingestion::{IngestionConfig, ingest_bytes};
use rust_rag_retrieval::{
    DEFAULT_WORKSPACE_ID, DocumentListOptions, EmbeddingProvider, FastEmbedProvider, IndexOutcome,
    IndexingOptions, InputKind, LocalEmbeddingModel, RetrievalError, SearchFilter, SearchOptions,
    Store, Workspace, embedding_models, model_is_downloaded,
};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let unique = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "rust-rag-retrieval-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("temporary test directory should be created");
        Self(path)
    }

    fn database(&self) -> PathBuf {
        self.0.join("index.sqlite3")
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("temporary test directory should be removed");
    }
}

#[derive(Clone, Copy)]
enum MockMode {
    Hashed,
    Hybrid,
}

struct MockProvider {
    model_id: String,
    dimensions: usize,
    mode: MockMode,
}

impl MockProvider {
    fn hashed() -> Self {
        Self {
            model_id: "deterministic-test-model".to_owned(),
            dimensions: 64,
            mode: MockMode::Hashed,
        }
    }

    fn hybrid() -> Self {
        Self {
            model_id: "hybrid-test-model".to_owned(),
            dimensions: 2,
            mode: MockMode::Hybrid,
        }
    }

    fn vector(&self, text: &str, kind: InputKind) -> Vec<f32> {
        match self.mode {
            MockMode::Hybrid if kind == InputKind::Query => vec![1.0, 0.0],
            MockMode::Hybrid if text.contains("dominant") => vec![1.0, 0.0],
            MockMode::Hybrid if text.contains("hybrid-candidate") => vec![0.8, 0.6],
            MockMode::Hybrid if text.contains("vector-third") => vec![0.3, 0.95],
            MockMode::Hybrid => vec![0.0, 1.0],
            MockMode::Hashed => hash_embedding(text, self.dimensions),
        }
    }
}

impl EmbeddingProvider for MockProvider {
    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn embed(&mut self, texts: &[&str], kind: InputKind) -> Result<Vec<Vec<f32>>, RetrievalError> {
        Ok(texts.iter().map(|text| self.vector(text, kind)).collect())
    }
}

struct WrongDimensionProvider;

impl EmbeddingProvider for WrongDimensionProvider {
    fn model_id(&self) -> &str {
        "wrong-dimension-model"
    }

    fn dimensions(&self) -> usize {
        2
    }

    fn embed(&mut self, texts: &[&str], _kind: InputKind) -> Result<Vec<Vec<f32>>, RetrievalError> {
        Ok(texts.iter().map(|_| vec![1.0, 0.0, 0.0]).collect())
    }
}

fn hash_embedding(text: &str, dimensions: usize) -> Vec<f32> {
    let mut vector = vec![0.0; dimensions];
    for token in text
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
    {
        let mut hasher = DefaultHasher::new();
        token.to_lowercase().hash(&mut hasher);
        let hash = hasher.finish();
        let position = (hash as usize) % dimensions;
        let sign = if hash & (1 << 63) == 0 { 1.0 } else { -1.0 };
        vector[position] += sign;
    }
    if vector.iter().all(|value| *value == 0.0) {
        vector[0] = 1.0;
    }
    vector
}

fn ingest(filename: &str, contents: &str) -> rust_rag_ingestion::Document {
    ingest_bytes(filename, contents.as_bytes(), &IngestionConfig::default())
        .expect("test document should ingest")
}

#[test]
fn retrieves_turkish_and_english_text_and_keeps_source_metadata() {
    let directory = TestDirectory::new();
    let mut store = Store::open(directory.database()).expect("database should open");
    let mut provider = MockProvider::hashed();
    let turkish = ingest("turkish.txt", "İstanbul Türkçe bilgi ve yerel arama.");
    let english = ingest(
        "english.md",
        "# Search Notes\n\nEnglish retrieval keeps document citations.",
    );
    store
        .index_document(&turkish, &mut provider, IndexingOptions::default())
        .expect("Turkish document should index");
    store
        .index_document(&english, &mut provider, IndexingOptions::default())
        .expect("English document should index");

    let turkish_results = store
        .search("İstanbul Türkçe", &mut provider, &SearchOptions::default())
        .expect("Turkish search should succeed");
    assert_eq!(turkish_results[0].filename, "turkish.txt");
    assert_eq!(turkish_results[0].document_id, turkish.metadata.id.as_str());
    assert_eq!(turkish_results[0].page_number, None);

    let english_results = store
        .search(
            "English retrieval",
            &mut provider,
            &SearchOptions::default(),
        )
        .expect("English search should succeed");
    assert_eq!(english_results[0].filename, "english.md");
    assert_eq!(
        english_results[0].section_title.as_deref(),
        Some("Search Notes")
    );
    assert!(english_results[0].text.contains("English retrieval"));

    let preview = store
        .preview_document(english.metadata.id.as_str(), 10)
        .expect("document preview should succeed");
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].page_number, None);
    assert_eq!(preview[0].section_title.as_deref(), Some("Search Notes"));
    assert!(preview[0].text.contains("English retrieval"));
}

#[test]
fn persists_index_across_store_reopen_and_prevents_duplicates() {
    let directory = TestDirectory::new();
    let document = ingest("restart.txt", "offline persistence example");
    let mut provider = MockProvider::hashed();
    {
        let mut store = Store::open(directory.database()).expect("database should open");
        assert_eq!(
            store
                .index_document(&document, &mut provider, IndexingOptions::default())
                .expect("document should index"),
            IndexOutcome::Indexed { chunks: 1 }
        );
        assert_eq!(
            store
                .index_document(&document, &mut provider, IndexingOptions::default())
                .expect("duplicate should be recognized"),
            IndexOutcome::AlreadyIndexed { chunks: 1 }
        );
    }

    let store = Store::open(directory.database()).expect("database should reopen");
    let results = store
        .search("persistence", &mut provider, &SearchOptions::default())
        .expect("persistent data should be searchable");
    assert_eq!(results[0].filename, "restart.txt");
    assert_eq!(
        store.list_documents().expect("list should succeed").len(),
        1
    );
}

#[test]
fn reindex_replaces_existing_chunks_and_delete_removes_document() {
    let directory = TestDirectory::new();
    let document = ingest("replace.txt", "replaceable offline text");
    let mut provider = MockProvider::hashed();
    let mut store = Store::open(directory.database()).expect("database should open");
    store
        .index_document(&document, &mut provider, IndexingOptions::default())
        .expect("first indexing should succeed");
    assert_eq!(
        store
            .index_document(
                &document,
                &mut provider,
                IndexingOptions {
                    reindex: true,
                    ..IndexingOptions::default()
                }
            )
            .expect("reindex should replace prior chunks"),
        IndexOutcome::Reindexed { chunks: 1 }
    );
    assert_eq!(
        store
            .list_documents()
            .expect("document listing should succeed")
            .len(),
        1
    );
    assert!(
        store
            .delete_document(document.metadata.id.as_str())
            .expect("document deletion should succeed")
    );
    assert!(
        store
            .list_documents()
            .expect("list should succeed")
            .is_empty()
    );
    assert!(
        store
            .search("replaceable", &mut provider, &SearchOptions::default())
            .is_err()
    );
}

#[test]
fn rejects_model_and_dimension_changes_until_index_is_rebuilt() {
    let directory = TestDirectory::new();
    let document = ingest("model.txt", "embedding compatibility check");
    let mut provider = MockProvider::hashed();
    let mut store = Store::open(directory.database()).expect("database should open");
    store
        .index_document(&document, &mut provider, IndexingOptions::default())
        .expect("document should index");

    let mut changed_model = MockProvider {
        model_id: "another-model".to_owned(),
        ..MockProvider::hashed()
    };
    assert!(matches!(
        store.search(
            "compatibility",
            &mut changed_model,
            &SearchOptions::default()
        ),
        Err(RetrievalError::IncompatibleEmbeddingModel { .. })
    ));

    let mut changed_dimensions = MockProvider {
        dimensions: 32,
        ..MockProvider::hashed()
    };
    assert!(matches!(
        store.search(
            "compatibility",
            &mut changed_dimensions,
            &SearchOptions::default()
        ),
        Err(RetrievalError::IncompatibleEmbeddingDimension { .. })
    ));
}

#[test]
fn embedding_reindex_updates_vectors_and_model_signature_atomically() {
    let directory = TestDirectory::new();
    let document = ingest("reembed.txt", "multilingual embedding migration");
    let mut store = Store::open(directory.database()).expect("database should open");
    let mut original = MockProvider::hashed();
    store
        .index_document(&document, &mut original, IndexingOptions::default())
        .expect("document should index");

    let mut replacement = MockProvider {
        model_id: "replacement-model".to_owned(),
        ..MockProvider::hashed()
    };
    assert_eq!(
        store
            .embedding_model_id()
            .expect("signature should be readable")
            .as_deref(),
        Some("deterministic-test-model")
    );
    assert_eq!(
        store
            .reindex_embeddings(&mut replacement, 1)
            .expect("re-embedding should succeed"),
        1
    );
    assert_eq!(
        store
            .embedding_model_id()
            .expect("new signature should be readable")
            .as_deref(),
        Some("replacement-model")
    );
    assert_eq!(
        store
            .search("migration", &mut replacement, &SearchOptions::default())
            .expect("search with replacement model should succeed")[0]
            .filename,
        "reembed.txt"
    );
}

#[test]
fn rejects_wrong_provider_vector_dimensions_and_rolls_back_indexing() {
    let directory = TestDirectory::new();
    let document = ingest("bad-vector.txt", "vector shape must match");
    let mut store = Store::open(directory.database()).expect("database should open");
    let error = store
        .index_document(
            &document,
            &mut WrongDimensionProvider,
            IndexingOptions::default(),
        )
        .expect_err("wrong vector dimension should be rejected");

    assert!(matches!(
        error,
        RetrievalError::InvalidEmbedding {
            expected: 2,
            actual: 3
        }
    ));
    assert!(
        store
            .list_documents()
            .expect("listing should work")
            .is_empty()
    );
}

#[test]
fn reciprocal_rank_fusion_rewards_results_matching_both_search_methods() {
    let directory = TestDirectory::new();
    let mut store = Store::open(directory.database()).expect("database should open");
    let mut provider = MockProvider::hybrid();
    for (filename, text) in [
        ("semantic.txt", "dominant semantic-only result"),
        ("hybrid.txt", "hybrid-candidate hybrid"),
        ("third.txt", "vector-third unrelated"),
        ("lexical.txt", "hybrid hybrid"),
    ] {
        store
            .index_document(
                &ingest(filename, text),
                &mut provider,
                IndexingOptions::default(),
            )
            .expect("hybrid test document should index");
    }

    let results = store
        .search(
            "hybrid",
            &mut provider,
            &SearchOptions {
                top_k: 4,
                ..SearchOptions::default()
            },
        )
        .expect("hybrid search should succeed");
    assert_eq!(results[0].filename, "hybrid.txt");
    assert!(results[0].semantic_rank.is_some());
    assert!(results[0].lexical_rank.is_some());
}

#[test]
fn metadata_filters_constrain_both_semantic_and_lexical_candidates() {
    let directory = TestDirectory::new();
    let mut store = Store::open(directory.database()).expect("database should open");
    let mut provider = MockProvider::hashed();
    for (filename, contents) in [
        ("first.txt", "shared local retrieval first"),
        ("second.txt", "shared local retrieval second"),
    ] {
        store
            .index_document(
                &ingest(filename, contents),
                &mut provider,
                IndexingOptions::default(),
            )
            .expect("document should index");
    }
    let results = store
        .search(
            "shared local",
            &mut provider,
            &SearchOptions {
                filter: SearchFilter {
                    filename: Some("second.txt".to_owned()),
                    ..SearchFilter::default()
                },
                ..SearchOptions::default()
            },
        )
        .expect("filtered search should succeed");
    assert!(!results.is_empty());
    assert!(results.iter().all(|result| result.filename == "second.txt"));
}

#[test]
fn missing_local_model_is_reported_without_attempting_a_download() {
    let directory = TestDirectory::new();
    assert!(
        !model_is_downloaded(LocalEmbeddingModel::MultilingualE5Small, &directory.0)
            .expect("model inventory should be readable")
    );
    let result = FastEmbedProvider::open(LocalEmbeddingModel::MultilingualE5Small, &directory.0, 8);
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("missing model files should fail before inference"),
    };
    assert!(matches!(error, RetrievalError::MissingModelFiles { .. }));
    assert!(error.to_string().contains("models download"));
}

#[test]
fn catalog_includes_lightweight_e5_and_quantized_bge_m3() {
    let models = embedding_models().expect("built-in model metadata should be available");
    assert_eq!(models[0].id, "multilingual-e5-small");
    assert_eq!(models[0].dimensions, 384);
    assert!(models[0].recommended);
    assert_eq!(models[1].id, "bge-m3");
    assert_eq!(models[1].dimensions, 1024);
    assert!(!models[1].recommended);
}

#[test]
fn page_metadata_is_retained_and_filterable() {
    let directory = TestDirectory::new();
    let pdf = make_pdf(&["first page", "Turkish source citation"]);
    let document = ingest_bytes("pages.pdf", &pdf, &IngestionConfig::default())
        .expect("two-page PDF should ingest");
    let mut store = Store::open(directory.database()).expect("database should open");
    let mut provider = MockProvider::hashed();
    store
        .index_document(&document, &mut provider, IndexingOptions::default())
        .expect("PDF should index");

    let results = store
        .search(
            "citation",
            &mut provider,
            &SearchOptions {
                filter: SearchFilter {
                    page_number: Some(2),
                    ..SearchFilter::default()
                },
                ..SearchOptions::default()
            },
        )
        .expect("page-filtered search should succeed");
    assert!(!results.is_empty());
    assert!(results.iter().all(|result| result.page_number == Some(2)));
}

#[test]
fn legacy_database_migrates_existing_documents_into_default_workspace() {
    let directory = TestDirectory::new();
    let connection = Connection::open(directory.database()).expect("legacy database should open");
    connection
        .execute_batch(
            "CREATE TABLE metadata (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
             CREATE TABLE documents (
                 document_id TEXT PRIMARY KEY NOT NULL,
                 filename TEXT NOT NULL,
                 file_type TEXT NOT NULL,
                 file_hash TEXT NOT NULL
             );
             CREATE TABLE chunks (
                 chunk_id TEXT PRIMARY KEY NOT NULL,
                 document_id TEXT NOT NULL REFERENCES documents(document_id) ON DELETE CASCADE,
                 page_number INTEGER, section_title TEXT, start_offset INTEGER NOT NULL,
                 end_offset INTEGER NOT NULL, content TEXT NOT NULL, embedding BLOB NOT NULL
             );
             CREATE VIRTUAL TABLE chunk_search USING fts5(
                 chunk_id UNINDEXED, content, tokenize = 'unicode61 remove_diacritics 0'
             );
             INSERT INTO documents VALUES
                 ('sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
                  'legacy.txt', 'txt', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa');",
        )
        .expect("legacy schema and document should be created");
    drop(connection);

    let store = Store::open(directory.database()).expect("legacy data should migrate");
    assert_eq!(
        store
            .workspace(DEFAULT_WORKSPACE_ID)
            .expect("default workspace should be created"),
        Workspace {
            id: DEFAULT_WORKSPACE_ID.to_owned(),
            name: "Default".to_owned(),
            created_at: store
                .workspace(DEFAULT_WORKSPACE_ID)
                .expect("default workspace should remain available")
                .created_at,
        }
    );
    assert_eq!(
        store
            .list_documents_in_workspace(
                DEFAULT_WORKSPACE_ID,
                DocumentListOptions {
                    query: None,
                    file_type: None,
                    sort_by: "name",
                    descending: false,
                    limit: 10,
                    offset: 0,
                },
            )
            .expect("legacy document should be in the default workspace")[0]
            .filename,
        "legacy.txt"
    );
}

#[test]
fn retrieval_is_strictly_scoped_to_workspace_memberships() {
    let directory = TestDirectory::new();
    let mut store = Store::open(directory.database()).expect("database should open");
    store
        .create_workspace("workspace-a", "Workspace A")
        .expect("first workspace should be created");
    store
        .create_workspace("workspace-b", "Workspace B")
        .expect("second workspace should be created");
    let shared = ingest("shared.txt", "shared workspace retrieval evidence");
    let mut provider = MockProvider::hashed();
    store
        .index_document_in_workspace(
            &shared,
            &mut provider,
            IndexingOptions::default(),
            "workspace-a",
            None,
            0,
        )
        .expect("document should be indexed in the first workspace");
    assert!(matches!(
        store
            .index_document_in_workspace(
                &shared,
                &mut provider,
                IndexingOptions::default(),
                "workspace-b",
                None,
                0,
            )
            .expect("duplicate content should be shared without duplicate vectors"),
        IndexOutcome::AlreadyIndexed { .. }
    ));
    store
        .index_document_in_workspace(
            &ingest("private.txt", "workspace b confidential evidence"),
            &mut provider,
            IndexingOptions::default(),
            "workspace-b",
            None,
            0,
        )
        .expect("private document should be indexed in the second workspace");

    let results = store
        .search(
            "evidence",
            &mut provider,
            &SearchOptions {
                filter: SearchFilter {
                    workspace_id: Some("workspace-a".to_owned()),
                    ..SearchFilter::default()
                },
                ..SearchOptions::default()
            },
        )
        .expect("workspace retrieval should succeed");
    assert!(!results.is_empty());
    assert!(results.iter().all(|result| result.filename == "shared.txt"));
    assert!(
        store
            .workspace_has_document("workspace-a", &shared.metadata.id.to_string())
            .expect("membership should be readable")
    );
    assert_eq!(
        store
            .list_documents_in_workspace(
                "workspace-a",
                DocumentListOptions {
                    query: None,
                    file_type: Some("txt"),
                    sort_by: "filename",
                    descending: false,
                    limit: 10,
                    offset: 0,
                },
            )
            .expect("case-insensitive document format filter should work")
            .len(),
        1
    );
}

#[test]
fn cancelled_chat_and_citations_persist_and_edit_truncates_following_turns() {
    let directory = TestDirectory::new();
    let mut store = Store::open(directory.database()).expect("database should open");
    store
        .create_conversation("chat-1", DEFAULT_WORKSPACE_ID, "New conversation")
        .expect("conversation should be created");
    assert!(
        store
            .prepare_conversation_turn(
                DEFAULT_WORKSPACE_ID,
                "chat-1",
                "user-1",
                "assistant-1",
                "What does this source say?",
                None,
            )
            .expect("first turn should be stored")
            .is_empty()
    );
    store
        .update_assistant_message(
            "assistant-1",
            "A partial answer",
            "cancelled",
            r#"[{"sourceId":"S1","documentId":"sha256:deleted","chunkId":"chunk-1","filename":"old.txt","pageNumber":2,"excerpt":"saved excerpt"}]"#,
            false,
            None,
        )
        .expect("cancelled response should persist");
    let history = store
        .prepare_conversation_turn(
            DEFAULT_WORKSPACE_ID,
            "chat-1",
            "user-2",
            "assistant-2",
            "Ask a follow-up",
            None,
        )
        .expect("follow-up should start");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].answer, "A partial answer");
    drop(store);

    let mut store = Store::open(directory.database()).expect("database should reopen");
    let messages = store
        .conversation_messages(DEFAULT_WORKSPACE_ID, "chat-1")
        .expect("stored messages should load");
    assert_eq!(messages[1].status, "cancelled");
    assert!(messages[1].citations_json.contains("saved excerpt"));
    assert_eq!(
        store
            .conversation(DEFAULT_WORKSPACE_ID, "chat-1")
            .expect("conversation should load")
            .title,
        "What does this source say?"
    );

    store
        .prepare_conversation_turn(
            DEFAULT_WORKSPACE_ID,
            "chat-1",
            "user-3",
            "assistant-3",
            "Reworded first question",
            Some("user-1"),
        )
        .expect("editing a previous message should truncate its later turns");
    let edited = store
        .conversation_messages(DEFAULT_WORKSPACE_ID, "chat-1")
        .expect("edited messages should load");
    assert_eq!(edited.len(), 2);
    assert_eq!(edited[0].content, "Reworded first question");
    assert_eq!(edited[1].status, "streaming");
}

fn make_pdf(pages: &[&str]) -> Vec<u8> {
    let font_id = 3 + pages.len() * 2;
    let page_references = (0..pages.len())
        .map(|index| format!("{} 0 R", 3 + index * 2))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{page_references}] /Count {} >>",
            pages.len()
        ),
    ];
    for (index, text) in pages.iter().enumerate() {
        let page_id = 3 + index * 2;
        let content_id = page_id + 1;
        let content = format!(
            "BT /F1 12 Tf 72 720 Td ({}) Tj ET",
            text.replace('(', "\\(").replace(')', "\\)")
        );
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 {font_id} 0 R >> >> \
             /Contents {content_id} 0 R >>"
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned());

    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}
