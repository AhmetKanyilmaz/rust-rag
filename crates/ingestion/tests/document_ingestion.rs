use std::io::{Cursor, Write};
use std::ops::Range;
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

use rust_rag_ingestion::{
    ChunkingConfig, IngestionConfig, IngestionError, Tokenizer, UnicodeWordTokenizer, ingest_bytes,
    ingest_bytes_with_tokenizer, ingest_file,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const DOCX_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr>
      <w:r><w:t>Giriş Bölümü</w:t></w:r>
    </w:p>
    <w:p><w:r><w:t>Türkçe &amp; English metin.</w:t></w:r></w:p>
  </w:body>
</w:document>"#;

#[test]
fn extracts_turkish_utf8_text_and_preserves_metadata() {
    let document = ingest_bytes(
        "turkish.txt",
        include_bytes!("fixtures/turkish.txt"),
        &IngestionConfig::default(),
    )
    .expect("Turkish UTF-8 fixture should ingest");

    assert_eq!(document.metadata.filename, "turkish.txt");
    assert_eq!(document.metadata.file_type.to_string(), "TXT");
    assert!(document.metadata.id.as_str().starts_with("sha256:"));
    assert_eq!(
        document.metadata.id.as_str(),
        document.metadata.file_hash.as_str()
    );
    assert!(document.text.contains("İstanbul'da Türkçe"));
    assert!(document.text.contains("\n\n"));
    assert!(document.text.contains("boşluklar normalize edilir"));
    assert!(!document.text.contains("  "));

    for chunk in &document.chunks {
        assert_eq!(
            &document.text[chunk.source.start_offset..chunk.source.end_offset],
            chunk.text
        );
        assert_eq!(chunk.source.document.id, document.metadata.id);
        assert_eq!(chunk.source.document.filename, "turkish.txt");
        assert_eq!(chunk.source.page_number, None);
    }
}

#[test]
fn extracts_markdown_headings_and_english_text() {
    let document = ingest_bytes(
        "english.md",
        include_bytes!("fixtures/english.md"),
        &IngestionConfig::default(),
    )
    .expect("Markdown fixture should ingest");

    assert!(document.text.contains("Architecture Notes"));
    assert!(document.text.contains("Local Processing"));
    assert!(document.text.contains("source filenames"));
    assert!(
        document
            .chunks
            .iter()
            .any(|chunk| chunk.source.section_title.as_deref() == Some("Architecture Notes"))
    );
    assert!(
        document
            .chunks
            .iter()
            .any(|chunk| chunk.source.section_title.as_deref() == Some("Local Processing"))
    );
}

#[test]
fn extracts_pdf_text_with_actual_page_numbers() {
    let pdf = make_pdf(&[Some("First page citation."), Some("Second page citation.")]);
    let document = ingest_bytes("pages.pdf", &pdf, &IngestionConfig::default())
        .expect("two-page PDF fixture should ingest");

    let pages: Vec<_> = document
        .chunks
        .iter()
        .filter_map(|chunk| chunk.source.page_number)
        .collect();
    assert!(document.text.contains("First page citation."));
    assert!(document.text.contains("Second page citation."));
    assert!(pages.contains(&1));
    assert!(pages.contains(&2));
    assert!(
        document
            .chunks
            .iter()
            .all(|chunk| chunk.source.page_number.is_some())
    );
}

#[test]
fn reports_ocr_for_a_pdf_with_no_extractable_text() {
    let pdf = make_pdf(&[None]);
    let error = ingest_bytes("scan.pdf", &pdf, &IngestionConfig::default())
        .expect_err("image-only PDF should not be treated as empty text");

    assert!(matches!(error, IngestionError::OcrRequired));
    assert!(error.to_string().contains("OCR"));
}

#[test]
fn extracts_docx_paragraphs_and_heading_metadata() {
    let bytes = make_docx(&[("word/document.xml", DOCX_XML.as_bytes())]);
    let document = ingest_bytes("report.docx", &bytes, &IngestionConfig::default())
        .expect("DOCX fixture should ingest");

    assert!(document.text.contains("Giriş Bölümü"));
    assert!(document.text.contains("Türkçe & English metin."));
    assert!(
        document
            .chunks
            .iter()
            .any(|chunk| { chunk.source.section_title.as_deref() == Some("Giriş Bölümü") })
    );
    assert_eq!(document.metadata.file_type.to_string(), "DOCX");
}

#[test]
fn chunks_overlap_and_obey_token_limits() {
    let config = IngestionConfig {
        chunking: ChunkingConfig {
            chunk_size_tokens: 4,
            overlap_tokens: 2,
        },
        ..IngestionConfig::default()
    };
    let document = ingest_bytes(
        "words.txt",
        b"one two three four five six seven eight nine ten",
        &config,
    )
    .expect("short-token chunks should ingest");

    assert!(document.chunks.len() > 2);
    assert!(document.chunks.iter().all(|chunk| chunk.token_count <= 4));
    for pair in document.chunks.windows(2) {
        assert!(pair[0].source.end_offset > pair[1].source.start_offset);
        let overlap = &document.text[pair[1].source.start_offset..pair[0].source.end_offset];
        assert_eq!(UnicodeWordTokenizer.token_offsets(overlap).len(), 2);
    }
}

#[test]
fn chunks_keep_unicode_and_only_use_valid_utf8_offsets() {
    let config = IngestionConfig {
        chunking: ChunkingConfig {
            chunk_size_tokens: 1,
            overlap_tokens: 0,
        },
        ..IngestionConfig::default()
    };
    let text = "İstanbul cafe\u{301} 🧪 東京";
    let document = ingest_bytes("unicode.txt", text.as_bytes(), &config)
        .expect("Unicode text should remain valid after chunking");

    assert!(document.text.contains("İstanbul"));
    assert!(document.text.contains("cafe\u{301}"));
    for chunk in &document.chunks {
        assert!(document.text.is_char_boundary(chunk.source.start_offset));
        assert!(document.text.is_char_boundary(chunk.source.end_offset));
        assert_eq!(
            &document.text[chunk.source.start_offset..chunk.source.end_offset],
            chunk.text
        );
    }
}

#[test]
fn identical_file_contents_have_duplicate_ids_across_filenames() {
    let first = ingest_bytes("first.txt", b"same content", &IngestionConfig::default())
        .expect("first copy should ingest");
    let second = ingest_bytes("second.txt", b"same content", &IngestionConfig::default())
        .expect("second copy should ingest");

    assert!(first.is_duplicate_of(&second));
    assert_eq!(first.metadata.id, second.metadata.id);
    assert_eq!(first.metadata.file_hash, second.metadata.file_hash);
}

#[test]
fn file_hash_is_sha256_of_the_original_bytes() {
    let document = ingest_bytes("hash.txt", b"abc", &IngestionConfig::default())
        .expect("hash fixture should ingest");

    assert_eq!(
        document.metadata.file_hash.as_str(),
        "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn prefers_sentence_boundaries_when_chunking() {
    let config = IngestionConfig {
        chunking: ChunkingConfig {
            chunk_size_tokens: 8,
            overlap_tokens: 1,
        },
        ..IngestionConfig::default()
    };
    let document = ingest_bytes(
        "sentences.txt",
        b"one two three four. five six seven eight. nine ten",
        &config,
    )
    .expect("sentence fixture should ingest");

    assert!(document.chunks[0].text.ends_with('.'));
    assert!(document.chunks[0].token_count < 8);
}

#[test]
fn prefers_paragraph_boundaries_when_chunking() {
    let config = IngestionConfig {
        chunking: ChunkingConfig {
            chunk_size_tokens: 8,
            overlap_tokens: 1,
        },
        ..IngestionConfig::default()
    };
    let document = ingest_bytes(
        "paragraphs.txt",
        b"one two three four five.\n\nsix seven eight nine ten.",
        &config,
    )
    .expect("paragraph fixture should ingest");

    assert!(document.chunks[0].text.ends_with('.'));
    assert_eq!(document.chunks[0].token_count, 6);
}

#[test]
fn rejects_unsupported_invalid_utf8_empty_and_corrupted_documents() {
    assert!(matches!(
        ingest_bytes("data.csv", b"a,b", &IngestionConfig::default()),
        Err(IngestionError::UnsupportedFormat(_))
    ));
    assert!(matches!(
        ingest_bytes("invalid.txt", &[0xff, 0xfe], &IngestionConfig::default()),
        Err(IngestionError::InvalidUtf8 { .. })
    ));
    assert!(matches!(
        ingest_bytes("empty.txt", b" \n\t", &IngestionConfig::default()),
        Err(IngestionError::EmptyDocument)
    ));
    assert!(matches!(
        ingest_bytes(
            "broken.docx",
            b"not a zip archive",
            &IngestionConfig::default()
        ),
        Err(IngestionError::CorruptedDocument {
            file_type: rust_rag_ingestion::FileType::Docx,
            ..
        })
    ));
    assert!(matches!(
        ingest_bytes(
            "broken.pdf",
            b"%PDF-not-a-document",
            &IngestionConfig::default()
        ),
        Err(IngestionError::CorruptedDocument {
            file_type: rust_rag_ingestion::FileType::Pdf,
            ..
        })
    ));
    let malformed_xml = make_docx(&[("word/document.xml", b"<w:document>")]);
    assert!(matches!(
        ingest_bytes(
            "malformed.docx",
            &malformed_xml,
            &IngestionConfig::default()
        ),
        Err(IngestionError::CorruptedDocument {
            file_type: rust_rag_ingestion::FileType::Docx,
            ..
        })
    ));
    let doctype_xml = make_docx(&[(
        "word/document.xml",
        b"<!DOCTYPE w:document [<!ENTITY x \"unsafe\">]><w:document>&x;</w:document>",
    )]);
    assert!(matches!(
        ingest_bytes("doctype.docx", &doctype_xml, &IngestionConfig::default()),
        Err(IngestionError::CorruptedDocument {
            file_type: rust_rag_ingestion::FileType::Docx,
            ..
        })
    ));
}

#[test]
fn enforces_input_and_docx_decompression_limits() {
    let mut config = IngestionConfig {
        max_file_size_bytes: 8,
        ..IngestionConfig::default()
    };
    assert!(matches!(
        ingest_bytes("large.txt", b"more than eight bytes", &config),
        Err(IngestionError::FileTooLarge { .. })
    ));

    let expanded = vec![b'x'; 4_096];
    let bytes = make_docx(&[
        ("word/document.xml", DOCX_XML.as_bytes()),
        ("word/media/large.bin", expanded.as_slice()),
    ]);
    config.max_file_size_bytes = 16 * 1024;
    config.max_docx_uncompressed_size_bytes = 1_024;
    config.max_docx_xml_size_bytes = 512;
    assert!(matches!(
        ingest_bytes("expanded.docx", &bytes, &config),
        Err(IngestionError::DocxExpansionLimitExceeded { .. })
    ));
}

#[test]
fn enforces_docx_entry_and_xml_limits() {
    let bytes = make_docx(&[
        ("word/document.xml", DOCX_XML.as_bytes()),
        ("word/styles.xml", b"<styles/>"),
    ]);
    let config = IngestionConfig {
        max_docx_entries: 1,
        ..IngestionConfig::default()
    };
    assert!(matches!(
        ingest_bytes("entries.docx", &bytes, &config),
        Err(IngestionError::DocxEntryLimitExceeded { .. })
    ));

    let config = IngestionConfig {
        max_docx_xml_size_bytes: 32,
        ..IngestionConfig::default()
    };
    assert!(matches!(
        ingest_bytes("xml-limit.docx", &bytes, &config),
        Err(IngestionError::DocxXmlLimitExceeded { .. })
    ));
}

#[test]
fn rejects_invalid_custom_tokenizer_offsets_without_slicing() {
    struct InvalidTokenizer;

    impl Tokenizer for InvalidTokenizer {
        fn token_offsets(&self, _text: &str) -> Vec<Range<usize>> {
            std::iter::once(1..2).collect()
        }
    }

    let error = ingest_bytes_with_tokenizer(
        "unicode.txt",
        "İ".as_bytes(),
        &IngestionConfig::default(),
        &InvalidTokenizer,
    )
    .expect_err("invalid UTF-8 byte boundary should be rejected");

    assert!(matches!(error, IngestionError::InvalidTokenizerOffsets));

    struct EmptyTokenizer;

    impl Tokenizer for EmptyTokenizer {
        fn token_offsets(&self, _text: &str) -> Vec<Range<usize>> {
            Vec::new()
        }
    }

    assert!(matches!(
        ingest_bytes_with_tokenizer(
            "text.txt",
            b"non-empty text",
            &IngestionConfig::default(),
            &EmptyTokenizer,
        ),
        Err(IngestionError::InvalidTokenizerOffsets)
    ));
}

#[test]
fn rejects_invalid_chunking_configuration() {
    let config = IngestionConfig {
        chunking: ChunkingConfig {
            chunk_size_tokens: 4,
            overlap_tokens: 4,
        },
        ..IngestionConfig::default()
    };

    assert!(matches!(
        ingest_bytes("config.txt", b"text", &config),
        Err(IngestionError::InvalidConfiguration(_))
    ));
}

#[test]
fn enforces_file_limit_when_reading_from_disk() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("rust-rag-ingestion-{}-{unique}.txt", process::id()));
    std::fs::write(&path, b"this file exceeds the configured limit")
        .expect("temporary test file should be writable");
    let config = IngestionConfig {
        max_file_size_bytes: 8,
        ..IngestionConfig::default()
    };

    let result = ingest_file(&path, &config);
    std::fs::remove_file(&path).expect("temporary test file should be removed");

    assert!(matches!(result, Err(IngestionError::FileTooLarge { .. })));
}

fn make_docx(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    archive
        .start_file("[Content_Types].xml", options)
        .expect("test DOCX content types entry should be created");
    archive
        .write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="xml" ContentType="application/xml"/>
</Types>"#,
        )
        .expect("test DOCX content types should be written");
    for (name, contents) in entries {
        archive
            .start_file(*name, options)
            .expect("test DOCX entry should be created");
        archive
            .write_all(contents)
            .expect("test DOCX contents should be written");
    }
    archive
        .finish()
        .expect("test DOCX archive should be finalized")
        .into_inner()
}

fn make_pdf(pages: &[Option<&str>]) -> Vec<u8> {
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

    for (index, page_text) in pages.iter().enumerate() {
        let page_id = 3 + index * 2;
        let content_id = page_id + 1;
        let stream = page_text
            .map(|text| {
                let escaped = text
                    .replace('\\', "\\\\")
                    .replace('(', "\\(")
                    .replace(')', "\\)");
                format!("BT /F1 12 Tf 72 720 Td ({escaped}) Tj ET")
            })
            .unwrap_or_default();
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 {font_id} 0 R >> >> \
             /Contents {content_id} 0 R >>"
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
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
