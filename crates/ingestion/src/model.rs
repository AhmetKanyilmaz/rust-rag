use std::fmt;
use std::path::Path;
use std::sync::Arc;

use crate::IngestionError;

/// A content-addressed, deterministic document identifier.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct DocumentId(String);

impl DocumentId {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DocumentId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// SHA-256 digest of the original file bytes.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FileHash(String);

impl FileHash {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FileHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Stable identifier for a chunk within a content-addressed document.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ChunkId(String);

impl ChunkId {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ChunkId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A supported source file format.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FileType {
    Pdf,
    Docx,
    Txt,
    Markdown,
}

impl FileType {
    pub(crate) fn from_path(path: &Path) -> Result<Self, IngestionError> {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();

        match extension.as_str() {
            "pdf" => Ok(Self::Pdf),
            "docx" => Ok(Self::Docx),
            "txt" => Ok(Self::Txt),
            "md" | "markdown" => Ok(Self::Markdown),
            _ => Err(IngestionError::UnsupportedFormat(if extension.is_empty() {
                "(no extension)".to_owned()
            } else {
                format!(".{extension}")
            })),
        }
    }
}

impl fmt::Display for FileType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Pdf => "PDF",
            Self::Docx => "DOCX",
            Self::Txt => "TXT",
            Self::Markdown => "Markdown",
        })
    }
}

/// Immutable metadata retained for the source document and all its chunks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentMetadata {
    pub id: DocumentId,
    pub filename: String,
    pub file_type: FileType,
    pub file_hash: FileHash,
}

/// Source location for one chunk. Offsets are UTF-8 byte offsets into
/// [`Document::text`], with an exclusive end offset.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkSourceMetadata {
    pub document: Arc<DocumentMetadata>,
    pub page_number: Option<u32>,
    pub section_title: Option<Arc<str>>,
    pub start_offset: usize,
    pub end_offset: usize,
}

/// A normalized, source-aware piece of document text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Chunk {
    pub id: ChunkId,
    pub text: String,
    pub token_count: usize,
    pub source: ChunkSourceMetadata,
}

/// Extracted normalized text and its source-preserving chunks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Document {
    pub metadata: Arc<DocumentMetadata>,
    pub text: String,
    pub chunks: Vec<Chunk>,
}

impl Document {
    /// Returns whether two documents have identical original file contents.
    pub fn is_duplicate_of(&self, other: &Self) -> bool {
        self.metadata.file_hash == other.metadata.file_hash
    }
}
