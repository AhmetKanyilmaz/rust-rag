//! Offline document extraction, normalization, and source-aware text chunking.

mod chunk;
mod config;
mod error;
mod extract;
mod model;
mod normalize;

pub use config::{ChunkingConfig, IngestionConfig, Tokenizer, UnicodeWordTokenizer};
pub use error::IngestionError;
pub use model::{
    Chunk, ChunkId, ChunkSourceMetadata, Document, DocumentId, DocumentMetadata, FileHash, FileType,
};

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use sha2::Digest;

/// Read, validate, extract, normalize, and chunk a document from disk.
pub fn ingest_file(
    path: impl AsRef<Path>,
    config: &IngestionConfig,
) -> Result<Document, IngestionError> {
    let path = path.as_ref();
    let file_type = FileType::from_path(path)?;
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(IngestionError::InvalidFilename)?;

    config.validate()?;

    let file = File::open(path)?;
    let mut bytes = Vec::new();
    let read_limit =
        config
            .max_file_size_bytes
            .checked_add(1)
            .ok_or(IngestionError::InvalidConfiguration(
                "max_file_size_bytes must leave room for the size-limit check",
            ))?;
    file.take(read_limit).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > config.max_file_size_bytes {
        return Err(IngestionError::FileTooLarge {
            limit_bytes: config.max_file_size_bytes,
        });
    }

    ingest_named_bytes(filename, file_type, &bytes, config, &UnicodeWordTokenizer)
}

/// Ingest in-memory document bytes, using the default Unicode word tokenizer.
pub fn ingest_bytes(
    filename: &str,
    bytes: &[u8],
    config: &IngestionConfig,
) -> Result<Document, IngestionError> {
    ingest_bytes_with_tokenizer(filename, bytes, config, &UnicodeWordTokenizer)
}

/// Ingest in-memory document bytes with a caller-provided tokenizer.
pub fn ingest_bytes_with_tokenizer(
    filename: &str,
    bytes: &[u8],
    config: &IngestionConfig,
    tokenizer: &dyn Tokenizer,
) -> Result<Document, IngestionError> {
    let path = Path::new(filename);
    let file_type = FileType::from_path(path)?;
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(IngestionError::InvalidFilename)?;
    ingest_named_bytes(filename, file_type, bytes, config, tokenizer)
}

fn ingest_named_bytes(
    filename: &str,
    file_type: FileType,
    bytes: &[u8],
    config: &IngestionConfig,
    tokenizer: &dyn Tokenizer,
) -> Result<Document, IngestionError> {
    config.validate()?;
    if bytes.len() as u64 > config.max_file_size_bytes {
        return Err(IngestionError::FileTooLarge {
            limit_bytes: config.max_file_size_bytes,
        });
    }

    let blocks = extract::extract_blocks(file_type, bytes, config)?;
    let (text, segments) = normalize::normalize_blocks(blocks);
    if text.is_empty() {
        return Err(IngestionError::EmptyDocument);
    }

    let digest = format!("{:x}", sha2::Sha256::digest(bytes));
    let metadata = Arc::new(DocumentMetadata {
        id: DocumentId::new(format!("sha256:{digest}")),
        filename: filename.to_owned(),
        file_type,
        file_hash: FileHash::new(format!("sha256:{digest}")),
    });
    let chunks = chunk::chunk_document(
        Arc::clone(&metadata),
        &text,
        &segments,
        &config.chunking,
        tokenizer,
    )?;
    if chunks.is_empty() {
        return Err(IngestionError::EmptyDocument);
    }

    Ok(Document {
        metadata,
        text,
        chunks,
    })
}
