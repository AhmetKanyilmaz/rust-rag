use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::{EmbeddingProvider, InputKind, RetrievalError};

const MODEL_KEY: &str = "embedding_model";
const DIMENSIONS_KEY: &str = "embedding_dimensions";

pub struct Store {
    connection: Connection,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexOutcome {
    Indexed { chunks: usize },
    AlreadyIndexed { chunks: usize },
    Reindexed { chunks: usize },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexingOptions {
    pub batch_size: usize,
    pub reindex: bool,
}

impl Default for IndexingOptions {
    fn default() -> Self {
        Self {
            batch_size: 16,
            reindex: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexedDocument {
    pub document_id: String,
    pub filename: String,
    pub file_type: String,
    pub file_hash: String,
    pub chunk_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentChunkPreview {
    pub chunk_id: String,
    pub page_number: Option<u32>,
    pub section_title: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SearchFilter {
    pub filename: Option<String>,
    pub document_id: Option<String>,
    pub page_number: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchOptions {
    pub top_k: usize,
    pub rrf_constant: usize,
    pub filter: SearchFilter,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            top_k: 5,
            rrf_constant: 60,
            filter: SearchFilter::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchResult {
    pub document_id: String,
    pub chunk_id: String,
    pub filename: String,
    pub page_number: Option<u32>,
    pub section_title: Option<String>,
    pub start_offset: usize,
    pub end_offset: usize,
    pub text: String,
    pub score: f64,
    pub semantic_rank: Option<usize>,
    pub lexical_rank: Option<usize>,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RetrievalError> {
        let path = path.as_ref();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        let _: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS metadata (
                 key TEXT PRIMARY KEY NOT NULL,
                 value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS documents (
                 document_id TEXT PRIMARY KEY NOT NULL,
                 filename TEXT NOT NULL,
                 file_type TEXT NOT NULL,
                 file_hash TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS chunks (
                 chunk_id TEXT PRIMARY KEY NOT NULL,
                 document_id TEXT NOT NULL REFERENCES documents(document_id) ON DELETE CASCADE,
                 page_number INTEGER,
                 section_title TEXT,
                 start_offset INTEGER NOT NULL,
                 end_offset INTEGER NOT NULL,
                 content TEXT NOT NULL,
                 embedding BLOB NOT NULL
             );
             CREATE INDEX IF NOT EXISTS chunks_document_id ON chunks(document_id);
             CREATE VIRTUAL TABLE IF NOT EXISTS chunk_search USING fts5(
                 chunk_id UNINDEXED,
                 content,
                 tokenize = 'unicode61 remove_diacritics 0'
             );",
        )?;
        Ok(Self { connection })
    }

    pub fn index_document(
        &mut self,
        document: &rust_rag_ingestion::Document,
        provider: &mut dyn EmbeddingProvider,
        options: IndexingOptions,
    ) -> Result<IndexOutcome, RetrievalError> {
        if options.batch_size == 0 {
            return Err(RetrievalError::InvalidInput(
                "indexing batch size must be greater than zero",
            ));
        }
        let dimensions = provider.dimensions();
        if dimensions == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding dimension must be greater than zero",
            ));
        }
        self.ensure_compatible(provider.model_id(), dimensions)?;

        let previous_count = self
            .connection
            .query_row(
                "SELECT COUNT(*) FROM chunks WHERE document_id = ?1",
                [document.metadata.id.as_str()],
                |row| row.get::<_, usize>(0),
            )
            .optional()?
            .unwrap_or(0);
        if previous_count > 0 && !options.reindex {
            return Ok(IndexOutcome::AlreadyIndexed {
                chunks: previous_count,
            });
        }
        if document.chunks.is_empty() {
            return Err(RetrievalError::InvalidInput(
                "cannot index a document without chunks",
            ));
        }

        let transaction = self.connection.transaction()?;
        write_embedding_signature(&transaction, provider.model_id(), dimensions)?;
        if previous_count > 0 {
            delete_document_in_transaction(&transaction, document.metadata.id.as_str())?;
        }
        transaction.execute(
            "INSERT INTO documents(document_id, filename, file_type, file_hash)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                document.metadata.id.as_str(),
                document.metadata.filename,
                document.metadata.file_type.to_string(),
                document.metadata.file_hash.as_str(),
            ],
        )?;

        {
            let mut chunk_statement = transaction.prepare(
                "INSERT INTO chunks(
                     chunk_id, document_id, page_number, section_title, start_offset,
                     end_offset, content, embedding
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            let mut search_statement = transaction
                .prepare("INSERT INTO chunk_search(chunk_id, content) VALUES (?1, ?2)")?;

            for batch in document.chunks.chunks(options.batch_size) {
                let texts: Vec<&str> = batch.iter().map(|chunk| chunk.text.as_str()).collect();
                let embeddings = provider.embed(&texts, InputKind::Passage)?;
                if embeddings.len() != batch.len() {
                    return Err(RetrievalError::InvalidEmbeddingCount {
                        expected: batch.len(),
                        actual: embeddings.len(),
                    });
                }

                for (chunk, embedding) in batch.iter().zip(embeddings) {
                    let normalized = normalize_embedding(embedding, dimensions)?;
                    let page = chunk.source.page_number.map(i64::from);
                    let start = i64::try_from(chunk.source.start_offset).map_err(|_| {
                        RetrievalError::InvalidInput("chunk offset exceeds SQLite range")
                    })?;
                    let end = i64::try_from(chunk.source.end_offset).map_err(|_| {
                        RetrievalError::InvalidInput("chunk offset exceeds SQLite range")
                    })?;
                    let encoded = encode_embedding(&normalized);
                    chunk_statement.execute(params![
                        chunk.id.as_str(),
                        document.metadata.id.as_str(),
                        page,
                        chunk.source.section_title.as_deref(),
                        start,
                        end,
                        chunk.text,
                        encoded,
                    ])?;
                    search_statement.execute(params![chunk.id.as_str(), chunk.text])?;
                }
            }
        }
        transaction.commit()?;

        Ok(if previous_count > 0 {
            IndexOutcome::Reindexed {
                chunks: document.chunks.len(),
            }
        } else {
            IndexOutcome::Indexed {
                chunks: document.chunks.len(),
            }
        })
    }

    pub fn search(
        &self,
        query: &str,
        provider: &mut dyn EmbeddingProvider,
        options: &SearchOptions,
    ) -> Result<Vec<SearchResult>, RetrievalError> {
        if query.trim().is_empty() {
            return Err(RetrievalError::InvalidInput(
                "search query must not be empty",
            ));
        }
        if options.top_k == 0 || options.rrf_constant == 0 {
            return Err(RetrievalError::InvalidInput(
                "top-k and reciprocal-rank-fusion constant must be greater than zero",
            ));
        }
        if provider.dimensions() == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding dimension must be greater than zero",
            ));
        }
        let configured_model: Option<String> = self
            .connection
            .query_row(
                "SELECT value FROM metadata WHERE key = ?1",
                [MODEL_KEY],
                |row| row.get(0),
            )
            .optional()?;
        if configured_model.is_none() {
            return Err(RetrievalError::NoEmbeddingModelConfigured);
        }
        self.ensure_compatible(provider.model_id(), provider.dimensions())?;
        let mut query_embedding = provider.embed(&[query], InputKind::Query)?;
        if query_embedding.len() != 1 {
            return Err(RetrievalError::InvalidEmbeddingCount {
                expected: 1,
                actual: query_embedding.len(),
            });
        }
        let query_embedding = normalize_embedding(
            query_embedding.pop().ok_or(RetrievalError::InvalidInput(
                "embedding provider returned no query vector",
            ))?,
            provider.dimensions(),
        )?;

        let candidate_limit = options.top_k.saturating_mul(4).max(options.top_k);
        let semantic =
            self.semantic_candidates(&query_embedding, candidate_limit, &options.filter)?;
        let lexical = self.lexical_candidates(query, candidate_limit, &options.filter)?;
        let mut results = HashMap::<String, SearchResult>::new();

        for (rank, (chunk_id, _similarity)) in semantic.into_iter().enumerate() {
            let mut result = self.load_search_result(&chunk_id)?;
            result.semantic_rank = Some(rank + 1);
            results.insert(chunk_id, result);
        }
        for (rank, result) in lexical.into_iter().enumerate() {
            let entry = results.entry(result.chunk_id.clone()).or_insert(result);
            entry.lexical_rank = Some(rank + 1);
        }

        for result in results.values_mut() {
            result.score = reciprocal_rank_score(
                result.semantic_rank,
                result.lexical_rank,
                options.rrf_constant,
            );
        }
        let mut results: Vec<_> = results.into_values().collect();
        results.sort_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then_with(|| left.document_id.cmp(&right.document_id))
                .then_with(|| left.chunk_id.cmp(&right.chunk_id))
        });
        results.truncate(options.top_k);
        Ok(results)
    }

    pub fn list_documents(&self) -> Result<Vec<IndexedDocument>, RetrievalError> {
        let mut statement = self.connection.prepare(
            "SELECT d.document_id, d.filename, d.file_type, d.file_hash, COUNT(c.chunk_id)
             FROM documents AS d
             LEFT JOIN chunks AS c ON c.document_id = d.document_id
             GROUP BY d.document_id, d.filename, d.file_type, d.file_hash
             ORDER BY d.filename, d.document_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(IndexedDocument {
                document_id: row.get(0)?,
                filename: row.get(1)?,
                file_type: row.get(2)?,
                file_hash: row.get(3)?,
                chunk_count: row.get(4)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn embedding_model_id(&self) -> Result<Option<String>, RetrievalError> {
        self.connection
            .query_row(
                "SELECT value FROM metadata WHERE key = ?1",
                [MODEL_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn reindex_embeddings(
        &mut self,
        provider: &mut dyn EmbeddingProvider,
        batch_size: usize,
    ) -> Result<usize, RetrievalError> {
        if batch_size == 0 || provider.dimensions() == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding batch size and dimension must be greater than zero",
            ));
        }

        let transaction = self.connection.transaction()?;
        let mut last_rowid = 0_i64;
        let mut processed = 0_usize;
        loop {
            let batch = {
                let mut statement = transaction.prepare(
                    "SELECT rowid, chunk_id, content FROM chunks
                     WHERE rowid > ?1 ORDER BY rowid LIMIT ?2",
                )?;
                let rows = statement.query_map(params![last_rowid, batch_size as i64], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            if batch.is_empty() {
                break;
            }

            let texts: Vec<&str> = batch.iter().map(|(_, _, text)| text.as_str()).collect();
            let embeddings = provider.embed(&texts, InputKind::Passage)?;
            if embeddings.len() != batch.len() {
                return Err(RetrievalError::InvalidEmbeddingCount {
                    expected: batch.len(),
                    actual: embeddings.len(),
                });
            }
            {
                let mut statement =
                    transaction.prepare("UPDATE chunks SET embedding = ?1 WHERE chunk_id = ?2")?;
                for ((_, chunk_id, _), embedding) in batch.iter().zip(embeddings) {
                    let normalized = normalize_embedding(embedding, provider.dimensions())?;
                    statement.execute(params![encode_embedding(&normalized), chunk_id])?;
                }
            }
            last_rowid = batch.last().map_or(last_rowid, |(rowid, _, _)| *rowid);
            processed = processed.saturating_add(batch.len());
        }
        if processed == 0 {
            return Err(RetrievalError::InvalidInput(
                "cannot reindex embeddings because the local index is empty",
            ));
        }
        write_embedding_signature(&transaction, provider.model_id(), provider.dimensions())?;
        transaction.commit()?;
        Ok(processed)
    }

    pub fn preview_document(
        &self,
        document_id: &str,
        limit: usize,
    ) -> Result<Vec<DocumentChunkPreview>, RetrievalError> {
        if !document_id.starts_with("sha256:")
            || document_id.len() != 71
            || !document_id[7..]
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(RetrievalError::InvalidInput(
                "document ID must be a SHA-256 identifier",
            ));
        }
        if !(1..=64).contains(&limit) {
            return Err(RetrievalError::InvalidInput(
                "document preview limit must be between 1 and 64",
            ));
        }
        let mut statement = self.connection.prepare(
            "SELECT chunk_id, page_number, section_title, content
             FROM chunks
             WHERE document_id = ?1
             ORDER BY COALESCE(page_number, 0), start_offset, chunk_id
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![document_id, limit as i64], |row| {
            let text: String = row.get(3)?;
            Ok(DocumentChunkPreview {
                chunk_id: row.get(0)?,
                page_number: row.get::<_, Option<i64>>(1)?.map(|value| value as u32),
                section_title: row.get(2)?,
                text: text.chars().take(4_000).collect(),
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn delete_document(&mut self, document_id: &str) -> Result<bool, RetrievalError> {
        let transaction = self.connection.transaction()?;
        let deleted = delete_document_in_transaction(&transaction, document_id)?;
        let remaining: usize =
            transaction.query_row("SELECT COUNT(*) FROM documents", [], |row| row.get(0))?;
        if remaining == 0 {
            transaction.execute(
                "DELETE FROM metadata WHERE key IN (?1, ?2)",
                params![MODEL_KEY, DIMENSIONS_KEY],
            )?;
        }
        transaction.commit()?;
        Ok(deleted)
    }

    fn ensure_compatible(&self, model_id: &str, dimensions: usize) -> Result<(), RetrievalError> {
        let stored_model = self
            .connection
            .query_row(
                "SELECT value FROM metadata WHERE key = ?1",
                [MODEL_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(stored_model) = stored_model else {
            return Ok(());
        };
        if stored_model != model_id {
            return Err(RetrievalError::IncompatibleEmbeddingModel {
                stored: stored_model,
                requested: model_id.to_owned(),
            });
        }
        let stored_dimensions: String = self.connection.query_row(
            "SELECT value FROM metadata WHERE key = ?1",
            [DIMENSIONS_KEY],
            |row| row.get(0),
        )?;
        let stored_dimensions = stored_dimensions
            .parse::<usize>()
            .map_err(|_| RetrievalError::InvalidInput("index has invalid embedding metadata"))?;
        if stored_dimensions != dimensions {
            return Err(RetrievalError::IncompatibleEmbeddingDimension {
                stored: stored_dimensions,
                requested: dimensions,
            });
        }
        Ok(())
    }

    fn semantic_candidates(
        &self,
        query: &[f32],
        limit: usize,
        filter: &SearchFilter,
    ) -> Result<Vec<(String, f32)>, RetrievalError> {
        let limit = limit.min(i64::MAX as usize);
        let mut statement = self.connection.prepare(
            "SELECT c.chunk_id, c.embedding
             FROM chunks AS c
             JOIN documents AS d ON d.document_id = c.document_id
             WHERE (?1 IS NULL OR d.filename = ?1)
               AND (?2 IS NULL OR d.document_id = ?2)
               AND (?3 IS NULL OR c.page_number = ?3)
             ORDER BY c.chunk_id",
        )?;
        let page_number = filter.page_number.map(i64::from);
        let mut rows = statement.query(params![
            filter.filename.as_deref(),
            filter.document_id.as_deref(),
            page_number,
        ])?;
        let mut top = BinaryHeap::<Reverse<RankedId>>::with_capacity(limit);

        while let Some(row) = rows.next()? {
            let chunk_id: String = row.get(0)?;
            let bytes: Vec<u8> = row.get(1)?;
            let embedding = decode_embedding(&bytes, query.len())?;
            let similarity = dot_product(query, &embedding);
            let candidate = RankedId {
                chunk_id,
                score: similarity,
            };
            if top.len() < limit {
                top.push(Reverse(candidate));
            } else if top.peek().is_some_and(|smallest| candidate > smallest.0) {
                top.pop();
                top.push(Reverse(candidate));
            }
        }
        let mut candidates: Vec<_> = top
            .into_iter()
            .map(|Reverse(item)| (item.chunk_id, item.score))
            .collect();
        candidates.sort_by(|left, right| {
            right
                .1
                .total_cmp(&left.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        Ok(candidates)
    }

    fn lexical_candidates(
        &self,
        query: &str,
        limit: usize,
        filter: &SearchFilter,
    ) -> Result<Vec<SearchResult>, RetrievalError> {
        let terms: Vec<_> = query
            .split(|character: char| !character.is_alphanumeric())
            .filter(|term| !term.is_empty())
            .map(|term| format!("\"{term}\""))
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.min(i64::MAX as usize);
        let fts_query = terms.join(" OR ");
        let page_number = filter.page_number.map(i64::from);
        let mut statement = self.connection.prepare(
            "SELECT c.document_id, c.chunk_id, d.filename, c.page_number,
                    c.section_title, c.start_offset, c.end_offset, c.content
             FROM chunk_search
             JOIN chunks AS c ON c.chunk_id = chunk_search.chunk_id
             JOIN documents AS d ON d.document_id = c.document_id
             WHERE chunk_search MATCH ?1
               AND (?2 IS NULL OR d.filename = ?2)
               AND (?3 IS NULL OR d.document_id = ?3)
               AND (?4 IS NULL OR c.page_number = ?4)
             ORDER BY bm25(chunk_search), c.chunk_id
             LIMIT ?5",
        )?;
        let rows = statement.query_map(
            params![
                fts_query,
                filter.filename.as_deref(),
                filter.document_id.as_deref(),
                page_number,
                limit as i64,
            ],
            |row| {
                Ok(SearchResult {
                    document_id: row.get(0)?,
                    chunk_id: row.get(1)?,
                    filename: row.get(2)?,
                    page_number: row.get::<_, Option<i64>>(3)?.map(|value| value as u32),
                    section_title: row.get(4)?,
                    start_offset: row.get::<_, i64>(5)? as usize,
                    end_offset: row.get::<_, i64>(6)? as usize,
                    text: row.get(7)?,
                    score: 0.0,
                    semantic_rank: None,
                    lexical_rank: None,
                })
            },
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    fn load_search_result(&self, chunk_id: &str) -> Result<SearchResult, RetrievalError> {
        self.connection
            .query_row(
                "SELECT c.document_id, c.chunk_id, d.filename, c.page_number,
                        c.section_title, c.start_offset, c.end_offset, c.content
                 FROM chunks AS c
                 JOIN documents AS d ON d.document_id = c.document_id
                 WHERE c.chunk_id = ?1",
                [chunk_id],
                |row| {
                    Ok(SearchResult {
                        document_id: row.get(0)?,
                        chunk_id: row.get(1)?,
                        filename: row.get(2)?,
                        page_number: row.get::<_, Option<i64>>(3)?.map(|value| value as u32),
                        section_title: row.get(4)?,
                        start_offset: row.get::<_, i64>(5)? as usize,
                        end_offset: row.get::<_, i64>(6)? as usize,
                        text: row.get(7)?,
                        score: 0.0,
                        semantic_rank: None,
                        lexical_rank: None,
                    })
                },
            )
            .optional()?
            .ok_or(RetrievalError::InvalidInput(
                "index entry disappeared while constructing search results",
            ))
    }
}

fn write_embedding_signature(
    transaction: &Transaction<'_>,
    model_id: &str,
    dimensions: usize,
) -> Result<(), RetrievalError> {
    transaction.execute(
        "INSERT INTO metadata(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![MODEL_KEY, model_id],
    )?;
    transaction.execute(
        "INSERT INTO metadata(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![DIMENSIONS_KEY, dimensions.to_string()],
    )?;
    Ok(())
}

fn delete_document_in_transaction(
    transaction: &Transaction<'_>,
    document_id: &str,
) -> Result<bool, RetrievalError> {
    transaction.execute(
        "DELETE FROM chunk_search
         WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE document_id = ?1)",
        [document_id],
    )?;
    let deleted = transaction.execute(
        "DELETE FROM documents WHERE document_id = ?1",
        [document_id],
    )?;
    Ok(deleted > 0)
}

fn normalize_embedding(
    mut embedding: Vec<f32>,
    expected_dimensions: usize,
) -> Result<Vec<f32>, RetrievalError> {
    if embedding.len() != expected_dimensions {
        return Err(RetrievalError::InvalidEmbedding {
            expected: expected_dimensions,
            actual: embedding.len(),
        });
    }
    if embedding.iter().any(|value| !value.is_finite()) {
        return Err(RetrievalError::InvalidInput(
            "embedding contains a non-finite value",
        ));
    }
    let norm = embedding
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt();
    if norm <= f32::EPSILON {
        return Err(RetrievalError::InvalidInput(
            "embedding vector must have a nonzero magnitude",
        ));
    }
    embedding.iter_mut().for_each(|value| *value /= norm);
    Ok(embedding)
}

fn encode_embedding(embedding: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(std::mem::size_of_val(embedding));
    for value in embedding {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn decode_embedding(bytes: &[u8], dimensions: usize) -> Result<Vec<f32>, RetrievalError> {
    if bytes.len() != dimensions * std::mem::size_of::<f32>() {
        return Err(RetrievalError::InvalidEmbedding {
            expected: dimensions,
            actual: bytes.len() / std::mem::size_of::<f32>(),
        });
    }
    let (chunks, _) = bytes.as_chunks::<4>();
    let embedding: Vec<f32> = chunks
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect();
    if embedding.iter().any(|value| !value.is_finite()) {
        return Err(RetrievalError::InvalidInput(
            "stored embedding contains a non-finite value",
        ));
    }
    Ok(embedding)
}

fn dot_product(left: &[f32], right: &[f32]) -> f32 {
    left.iter()
        .zip(right)
        .map(|(left, right)| left * right)
        .sum()
}

fn reciprocal_rank_score(
    semantic_rank: Option<usize>,
    lexical_rank: Option<usize>,
    constant: usize,
) -> f64 {
    let score = |rank: usize| 1.0 / (constant as f64 + rank as f64);
    semantic_rank.map_or(0.0, score) + lexical_rank.map_or(0.0, score)
}

struct RankedId {
    chunk_id: String,
    score: f32,
}

impl PartialEq for RankedId {
    fn eq(&self, other: &Self) -> bool {
        self.score.total_cmp(&other.score) == Ordering::Equal && self.chunk_id == other.chunk_id
    }
}

impl Eq for RankedId {}

impl PartialOrd for RankedId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RankedId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| other.chunk_id.cmp(&self.chunk_id))
    }
}
