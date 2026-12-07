use std::path::PathBuf;

use rust_rag_ingestion::{IngestionConfig, ingest_bytes};
use rust_rag_retrieval::{
    FastEmbedProvider, IndexingOptions, LocalEmbeddingModel, SearchOptions, Store,
};

#[test]
#[ignore = "requires an explicitly downloaded multilingual-e5-small model"]
fn multilingual_e5_retrieves_turkish_and_english_sources() -> Result<(), Box<dyn std::error::Error>>
{
    let cache_dir = std::env::var_os("RUST_RAG_MODEL_CACHE_DIR")
        .map(PathBuf::from)
        .ok_or("set RUST_RAG_MODEL_CACHE_DIR to the local model cache")?;
    let config = IngestionConfig::default();
    let turkish = ingest_bytes(
        "turkish.txt",
        "İstanbul'daki yerel arama sistemi belgeleri çevrimdışı indeksler.".as_bytes(),
        &config,
    )?;
    let english = ingest_bytes(
        "english.txt",
        b"Document citations preserve source filenames and page numbers.",
        &config,
    )?;

    let mut store = Store::open(":memory:")?;
    let mut provider =
        FastEmbedProvider::open(LocalEmbeddingModel::MultilingualE5Small, &cache_dir, 8)?;
    store.index_document(&turkish, &mut provider, IndexingOptions::default())?;
    store.index_document(&english, &mut provider, IndexingOptions::default())?;

    let turkish_results = store.search(
        "İstanbul'da hangi sistem belgeleri çevrimdışı indeksler?",
        &mut provider,
        &SearchOptions::default(),
    )?;
    let english_results = store.search(
        "How are source filenames and pages preserved in citations?",
        &mut provider,
        &SearchOptions::default(),
    )?;
    assert_eq!(
        turkish_results
            .first()
            .map(|result| result.filename.as_str()),
        Some("turkish.txt")
    );
    assert_eq!(
        english_results
            .first()
            .map(|result| result.filename.as_str()),
        Some("english.txt")
    );
    Ok(())
}
