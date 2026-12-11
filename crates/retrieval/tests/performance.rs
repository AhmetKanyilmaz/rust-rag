//! Deterministic retrieval performance harness for Phase 9.2.
//!
//! The corpus is synthetic and generated in-process, so the numbers are a
//! reproducible smoke measurement of this machine and this code path only. They
//! are not a hardware-target or production-corpus performance claim.
//!
//! Run explicitly with:
//! `cargo test -p rust-rag-retrieval --test performance -- --ignored --nocapture --test-threads=1`

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rust_rag_ingestion::{ChunkingConfig, IngestionConfig, ingest_bytes};
use rust_rag_retrieval::{
    EmbeddingProvider, IndexingOptions, InputKind, RetrievalError, SearchOptions, Store,
};

const DIMENSIONS: usize = 256;
const DOCUMENTS: usize = 40;
const WORDS_PER_DOCUMENT: usize = 2_000;
const TOP_K: usize = 10;
const WARMUP_QUERIES: usize = 3;
const MEASURED_QUERIES: usize = 20;

struct BenchDirectory(PathBuf);

impl BenchDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "rust-rag-performance-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        fs::create_dir_all(&path).expect("benchmark directory should be created");
        Self(path)
    }

    fn database(&self) -> PathBuf {
        self.0.join("index.sqlite3")
    }
}

impl Drop for BenchDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct BenchEmbedding {
    embedded: usize,
}

impl BenchEmbedding {
    fn vector(text: &str) -> Vec<f32> {
        let mut vector = vec![0.0_f32; DIMENSIONS];
        for token in text
            .split(|character: char| !character.is_alphanumeric())
            .filter(|token| !token.is_empty())
        {
            let mut hasher = DefaultHasher::new();
            token.hash(&mut hasher);
            let hash = hasher.finish();
            vector[(hash as usize) % DIMENSIONS] += 1.0;
            // Deterministic spread so distinct chunks are not orthogonal copies.
            let mut state = hash | 1;
            for _ in 0..4 {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                let slot = ((state >> 33) as usize) % DIMENSIONS;
                vector[slot] += ((state >> 13) & 0xff) as f32 / 2_550.0;
            }
        }
        if vector.iter().all(|value| *value == 0.0) {
            vector[0] = 1.0;
        }
        vector
    }
}

impl EmbeddingProvider for BenchEmbedding {
    fn model_id(&self) -> &str {
        "benchmark-embedding@1"
    }

    fn dimensions(&self) -> usize {
        DIMENSIONS
    }

    fn embed(&mut self, texts: &[&str], _kind: InputKind) -> Result<Vec<Vec<f32>>, RetrievalError> {
        self.embedded = self.embedded.saturating_add(texts.len());
        Ok(texts.iter().map(|text| Self::vector(text)).collect())
    }
}

fn document_text(document: usize) -> String {
    let mut text = String::with_capacity(WORDS_PER_DOCUMENT * 10);
    for word in 0..WORDS_PER_DOCUMENT {
        if word > 0 {
            text.push(' ');
        }
        let token = (document * 17 + word * 13) % 400;
        text.push_str("topic");
        text.push_str(&token.to_string());
    }
    text
}

fn benchmark_config() -> IngestionConfig {
    IngestionConfig {
        chunking: ChunkingConfig {
            chunk_size_tokens: 20,
            overlap_tokens: 0,
        },
        ..IngestionConfig::default()
    }
}

fn peak_rss_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find_map(|line| {
        let value = line.strip_prefix("VmHWM:")?;
        value
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
            .map(|kilobytes| kilobytes * 1024)
    })
}

fn database_size(path: &Path) -> u64 {
    ["", "-wal", "-shm"]
        .iter()
        .filter_map(|suffix| fs::metadata(format!("{}{suffix}", path.display())).ok())
        .map(|metadata| metadata.len())
        .sum()
}

fn percentile(sorted: &[Duration], fraction: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

fn millis(duration: Duration) -> String {
    format!("{:.2}", duration.as_secs_f64() * 1_000.0)
}

#[test]
#[ignore = "manual deterministic retrieval performance harness"]
fn synthetic_corpus_search_latency_and_memory() {
    let directory = BenchDirectory::new();
    let baseline_rss = peak_rss_bytes();
    let mut provider = BenchEmbedding::default();
    let mut store = Store::open(directory.database()).expect("benchmark index should open");
    let config = benchmark_config();

    let index_started = Instant::now();
    let mut chunks = 0_usize;
    for document in 0..DOCUMENTS {
        let contents = document_text(document);
        let ingested = ingest_bytes(
            &format!("bench-{document}.txt"),
            contents.as_bytes(),
            &config,
        )
        .expect("synthetic document should ingest");
        chunks += ingested.chunks.len();
        store
            .index_document(&ingested, &mut provider, IndexingOptions::default())
            .expect("synthetic document should index");
    }
    let index_elapsed = index_started.elapsed();

    let queries: Vec<String> = (0..WARMUP_QUERIES + MEASURED_QUERIES)
        .map(|query| format!("topic{}", (query * 37) % 400))
        .collect();
    let options = SearchOptions {
        top_k: TOP_K,
        ..SearchOptions::default()
    };
    let mut timings = Vec::with_capacity(MEASURED_QUERIES);
    let mut returned = 0_usize;
    for (index, query) in queries.iter().enumerate() {
        let started = Instant::now();
        let results = store
            .search(query, &mut provider, &options)
            .expect("benchmark search should succeed");
        let elapsed = started.elapsed();
        assert!(!results.is_empty(), "synthetic queries must match chunks");
        if index >= WARMUP_QUERIES {
            timings.push(elapsed);
            returned += results.len();
        }
    }
    timings.sort();

    let total: Duration = timings.iter().sum();
    let mean = total / u32::try_from(timings.len()).unwrap_or(1);
    let peak_rss = peak_rss_bytes();
    println!(
        "BENCH chunks={chunks} documents={DOCUMENTS} dimensions={DIMENSIONS} top_k={TOP_K} \
         index_ms={} embedded_vectors={} db_bytes={}",
        millis(index_elapsed),
        provider.embedded,
        database_size(&directory.database())
    );
    println!(
        "BENCH searches={} returned_total={returned} min_ms={} median_ms={} p95_ms={} max_ms={} \
         mean_ms={}",
        timings.len(),
        millis(timings.first().copied().unwrap_or_default()),
        millis(percentile(&timings, 0.5)),
        millis(percentile(&timings, 0.95)),
        millis(timings.last().copied().unwrap_or_default()),
        millis(mean)
    );
    println!(
        "BENCH peak_rss_before_bytes={} peak_rss_after_bytes={}",
        baseline_rss.unwrap_or(0),
        peak_rss.unwrap_or(0)
    );
}
