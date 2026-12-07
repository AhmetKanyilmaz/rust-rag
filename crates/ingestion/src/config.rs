use std::ops::Range;

use crate::IngestionError;

/// Maximum input and DOCX expansion sizes, plus the chunking policy.
#[derive(Clone, Debug)]
pub struct IngestionConfig {
    pub max_file_size_bytes: u64,
    pub max_docx_uncompressed_size_bytes: u64,
    pub max_docx_xml_size_bytes: u64,
    pub max_docx_entries: usize,
    pub chunking: ChunkingConfig,
}

impl Default for IngestionConfig {
    fn default() -> Self {
        Self {
            max_file_size_bytes: 32 * 1024 * 1024,
            max_docx_uncompressed_size_bytes: 64 * 1024 * 1024,
            max_docx_xml_size_bytes: 16 * 1024 * 1024,
            max_docx_entries: 2_048,
            chunking: ChunkingConfig::default(),
        }
    }
}

impl IngestionConfig {
    pub(crate) fn validate(&self) -> Result<(), IngestionError> {
        if self.max_file_size_bytes == 0 {
            return Err(IngestionError::InvalidConfiguration(
                "max_file_size_bytes must be greater than zero",
            ));
        }
        if self.max_docx_uncompressed_size_bytes == 0
            || self.max_docx_xml_size_bytes == 0
            || self.max_docx_xml_size_bytes > self.max_docx_uncompressed_size_bytes
            || self.max_docx_xml_size_bytes == u64::MAX
        {
            return Err(IngestionError::InvalidConfiguration(
                "DOCX XML and total decompression limits must be nonzero, and the XML limit \
                 cannot exceed the total limit or u64::MAX - 1",
            ));
        }
        if self.max_docx_entries == 0 {
            return Err(IngestionError::InvalidConfiguration(
                "max_docx_entries must be greater than zero",
            ));
        }
        if self.max_file_size_bytes == u64::MAX {
            return Err(IngestionError::InvalidConfiguration(
                "max_file_size_bytes must leave room for the size-limit check",
            ));
        }
        self.chunking.validate()
    }
}

/// Token-based chunk sizing. The default is 512 tokens with a 64-token overlap.
#[derive(Clone, Debug)]
pub struct ChunkingConfig {
    pub chunk_size_tokens: usize,
    pub overlap_tokens: usize,
}

impl Default for ChunkingConfig {
    fn default() -> Self {
        Self {
            chunk_size_tokens: 512,
            overlap_tokens: 64,
        }
    }
}

impl ChunkingConfig {
    fn validate(&self) -> Result<(), IngestionError> {
        if self.chunk_size_tokens == 0 {
            return Err(IngestionError::InvalidConfiguration(
                "chunk_size_tokens must be greater than zero",
            ));
        }
        if self.overlap_tokens >= self.chunk_size_tokens {
            return Err(IngestionError::InvalidConfiguration(
                "overlap_tokens must be less than chunk_size_tokens",
            ));
        }
        Ok(())
    }
}

/// Supplies byte ranges for tokens in a UTF-8 string.
///
/// Implementations must return ordered, non-overlapping ranges on UTF-8
/// character boundaries. The chunker validates these invariants before slicing.
pub trait Tokenizer {
    fn token_offsets(&self, text: &str) -> Vec<Range<usize>>;
}

/// A Unicode word-boundary tokenizer suitable for language-independent sizing.
///
/// This is a word-based estimate, not the subword tokenizer of a particular LLM.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnicodeWordTokenizer;

impl Tokenizer for UnicodeWordTokenizer {
    fn token_offsets(&self, text: &str) -> Vec<Range<usize>> {
        use unicode_segmentation::UnicodeSegmentation;

        text.split_word_bound_indices()
            .filter(|(_, token)| !token.chars().all(char::is_whitespace))
            .map(|(start, token)| start..start + token.len())
            .collect()
    }
}
