use std::fmt;
use std::io;

use crate::FileType;

/// An actionable error returned while validating or processing a document.
#[derive(Debug)]
pub enum IngestionError {
    Io(io::Error),
    UnsupportedFormat(String),
    InvalidFilename,
    InvalidConfiguration(&'static str),
    FileTooLarge { limit_bytes: u64 },
    InvalidUtf8 { valid_up_to: usize },
    CorruptedDocument { file_type: FileType, reason: String },
    EmptyDocument,
    OcrRequired,
    EncryptedPdf,
    PdfParserPanicked,
    DocxEntryLimitExceeded { limit: usize },
    DocxExpansionLimitExceeded { limit_bytes: u64 },
    DocxXmlLimitExceeded { limit_bytes: u64 },
    InvalidTokenizerOffsets,
}

impl fmt::Display for IngestionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "could not read document: {error}"),
            Self::UnsupportedFormat(extension) => {
                write!(formatter, "unsupported document format: {extension}")
            }
            Self::InvalidFilename => formatter.write_str("document filename must be valid UTF-8"),
            Self::InvalidConfiguration(reason) => {
                write!(formatter, "invalid ingestion configuration: {reason}")
            }
            Self::FileTooLarge { limit_bytes } => {
                write!(
                    formatter,
                    "document exceeds the {limit_bytes}-byte file size limit"
                )
            }
            Self::InvalidUtf8 { valid_up_to } => {
                write!(
                    formatter,
                    "text file is not valid UTF-8 at byte {valid_up_to}"
                )
            }
            Self::CorruptedDocument { file_type, reason } => {
                write!(formatter, "could not parse {file_type}: {reason}")
            }
            Self::EmptyDocument => formatter.write_str("document contains no extractable text"),
            Self::OcrRequired => formatter.write_str(
                "PDF contains no extractable text; scanned or image-only PDFs require OCR, \
                 which is not implemented",
            ),
            Self::EncryptedPdf => {
                formatter.write_str("encrypted PDFs are not supported; provide an unencrypted PDF")
            }
            Self::PdfParserPanicked => {
                formatter.write_str("PDF parser stopped unexpectedly while reading this document")
            }
            Self::DocxEntryLimitExceeded { limit } => {
                write!(formatter, "DOCX archive exceeds the {limit}-entry limit")
            }
            Self::DocxExpansionLimitExceeded { limit_bytes } => write!(
                formatter,
                "DOCX archive exceeds the {limit_bytes}-byte decompression limit"
            ),
            Self::DocxXmlLimitExceeded { limit_bytes } => write!(
                formatter,
                "DOCX document XML exceeds the {limit_bytes}-byte extraction limit"
            ),
            Self::InvalidTokenizerOffsets => formatter.write_str(
                "tokenizer returned unordered, overlapping, empty, or invalid UTF-8 byte ranges",
            ),
        }
    }
}

impl std::error::Error for IngestionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for IngestionError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
