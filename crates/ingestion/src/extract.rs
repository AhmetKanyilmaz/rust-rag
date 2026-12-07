use std::io::{Cursor, Read};
use std::sync::Arc;

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use zip::ZipArchive;

use crate::IngestionError;
use crate::config::IngestionConfig;
use crate::model::FileType;

const MAX_DOCX_XML_DEPTH: usize = 256;

#[derive(Clone, Debug)]
pub(crate) struct RawBlock {
    pub text: String,
    pub page_number: Option<u32>,
    pub section_title: Option<Arc<str>>,
}

pub(crate) fn extract_blocks(
    file_type: FileType,
    bytes: &[u8],
    config: &IngestionConfig,
) -> Result<Vec<RawBlock>, IngestionError> {
    match file_type {
        FileType::Txt | FileType::Markdown => extract_text_file(file_type, bytes),
        FileType::Pdf => extract_pdf(bytes),
        FileType::Docx => extract_docx(bytes, config),
    }
}

fn extract_text_file(file_type: FileType, bytes: &[u8]) -> Result<Vec<RawBlock>, IngestionError> {
    let text = std::str::from_utf8(bytes).map_err(|error| IngestionError::InvalidUtf8 {
        valid_up_to: error.valid_up_to(),
    })?;
    Ok(text_blocks(text, file_type == FileType::Markdown, None))
}

fn text_blocks(text: &str, markdown: bool, page_number: Option<u32>) -> Vec<RawBlock> {
    let mut blocks = Vec::new();
    let mut current_section: Option<Arc<str>> = None;
    let mut paragraph = Vec::new();

    for line in text.lines() {
        let line = line.trim();
        if markdown {
            if let Some(title) = atx_heading(line) {
                flush_paragraph(
                    &mut blocks,
                    &mut paragraph,
                    page_number,
                    current_section.as_ref(),
                );
                current_section = Some(Arc::from(title.as_str()));
                blocks.push(RawBlock {
                    text: title,
                    page_number,
                    section_title: current_section.clone(),
                });
                continue;
            }

            if setext_heading(line) && !paragraph.is_empty() {
                let title = paragraph.join(" ");
                paragraph.clear();
                current_section = Some(Arc::from(title.as_str()));
                blocks.push(RawBlock {
                    text: title,
                    page_number,
                    section_title: current_section.clone(),
                });
                continue;
            }
        }

        if line.is_empty() {
            flush_paragraph(
                &mut blocks,
                &mut paragraph,
                page_number,
                current_section.as_ref(),
            );
        } else {
            paragraph.push(line.to_owned());
        }
    }

    flush_paragraph(
        &mut blocks,
        &mut paragraph,
        page_number,
        current_section.as_ref(),
    );
    blocks
}

fn atx_heading(line: &str) -> Option<String> {
    let hash_count = line.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=6).contains(&hash_count)
        || line
            .as_bytes()
            .get(hash_count)
            .is_some_and(|byte| !byte.is_ascii_whitespace())
    {
        return None;
    }

    let title = line[hash_count..]
        .trim()
        .trim_end_matches('#')
        .trim()
        .to_owned();
    (!title.is_empty()).then_some(title)
}

fn setext_heading(line: &str) -> bool {
    line.len() >= 3
        && (line.chars().all(|character| character == '=')
            || line.chars().all(|character| character == '-'))
}

fn flush_paragraph(
    blocks: &mut Vec<RawBlock>,
    paragraph: &mut Vec<String>,
    page_number: Option<u32>,
    section_title: Option<&Arc<str>>,
) {
    if paragraph.is_empty() {
        return;
    }
    blocks.push(RawBlock {
        text: paragraph.join(" "),
        page_number,
        section_title: section_title.cloned(),
    });
    paragraph.clear();
}

fn extract_pdf(bytes: &[u8]) -> Result<Vec<RawBlock>, IngestionError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| extract_pdf_inner(bytes)))
        .map_err(|_| IngestionError::PdfParserPanicked)?
}

fn extract_pdf_inner(bytes: &[u8]) -> Result<Vec<RawBlock>, IngestionError> {
    let document = pdf_extract::Document::load_mem(bytes).map_err(|error| {
        IngestionError::CorruptedDocument {
            file_type: FileType::Pdf,
            reason: error.to_string(),
        }
    })?;
    if document.is_encrypted() {
        return Err(IngestionError::EncryptedPdf);
    }

    let pages = document.get_pages();
    if pages.is_empty() {
        return Err(IngestionError::CorruptedDocument {
            file_type: FileType::Pdf,
            reason: "PDF has no pages".to_owned(),
        });
    }

    let mut blocks = Vec::new();
    for page_number in pages.keys().copied() {
        let mut page_text = String::new();
        {
            let mut output = pdf_extract::PlainTextOutput::new(&mut page_text);
            pdf_extract::output_doc_page(&document, &mut output, page_number).map_err(|error| {
                IngestionError::CorruptedDocument {
                    file_type: FileType::Pdf,
                    reason: error.to_string(),
                }
            })?;
        }
        blocks.extend(text_blocks(&page_text, false, Some(page_number)));
    }

    if blocks.is_empty() {
        return Err(IngestionError::OcrRequired);
    }
    Ok(blocks)
}

fn extract_docx(bytes: &[u8], config: &IngestionConfig) -> Result<Vec<RawBlock>, IngestionError> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|error| IngestionError::CorruptedDocument {
            file_type: FileType::Docx,
            reason: error.to_string(),
        })?;

    if archive.len() > config.max_docx_entries {
        return Err(IngestionError::DocxEntryLimitExceeded {
            limit: config.max_docx_entries,
        });
    }

    let mut total_uncompressed_size = 0_u64;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| IngestionError::CorruptedDocument {
                file_type: FileType::Docx,
                reason: error.to_string(),
            })?;
        total_uncompressed_size = total_uncompressed_size.checked_add(entry.size()).ok_or(
            IngestionError::DocxExpansionLimitExceeded {
                limit_bytes: config.max_docx_uncompressed_size_bytes,
            },
        )?;
        if total_uncompressed_size > config.max_docx_uncompressed_size_bytes {
            return Err(IngestionError::DocxExpansionLimitExceeded {
                limit_bytes: config.max_docx_uncompressed_size_bytes,
            });
        }
    }

    let content_type_entries = archive
        .file_names()
        .filter(|name| *name == "[Content_Types].xml")
        .count();
    if content_type_entries != 1 {
        return Err(IngestionError::CorruptedDocument {
            file_type: FileType::Docx,
            reason: "archive must contain exactly one [Content_Types].xml entry".to_owned(),
        });
    }

    let document_entries = archive
        .file_names()
        .filter(|name| *name == "word/document.xml")
        .count();
    if document_entries != 1 {
        return Err(IngestionError::CorruptedDocument {
            file_type: FileType::Docx,
            reason: if document_entries == 0 {
                "archive is missing word/document.xml".to_owned()
            } else {
                "archive contains multiple word/document.xml entries".to_owned()
            },
        });
    }

    let entry = archive.by_name("word/document.xml").map_err(|error| {
        IngestionError::CorruptedDocument {
            file_type: FileType::Docx,
            reason: error.to_string(),
        }
    })?;
    if entry.size() > config.max_docx_xml_size_bytes {
        return Err(IngestionError::DocxXmlLimitExceeded {
            limit_bytes: config.max_docx_xml_size_bytes,
        });
    }

    let read_limit = config.max_docx_xml_size_bytes.checked_add(1).ok_or(
        IngestionError::InvalidConfiguration(
            "max_docx_xml_size_bytes must leave room for the size-limit check",
        ),
    )?;
    let mut xml = Vec::new();
    entry.take(read_limit).read_to_end(&mut xml)?;
    if xml.len() as u64 > config.max_docx_xml_size_bytes {
        return Err(IngestionError::DocxXmlLimitExceeded {
            limit_bytes: config.max_docx_xml_size_bytes,
        });
    }
    parse_docx_xml(&xml)
}

#[derive(Default)]
struct DocxParagraph {
    text: String,
    is_heading: bool,
}

fn parse_docx_xml(xml: &[u8]) -> Result<Vec<RawBlock>, IngestionError> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);

    let mut blocks = Vec::new();
    let mut paragraph: Option<DocxParagraph> = None;
    let mut current_section: Option<Arc<str>> = None;
    let mut deleted_depth = 0_usize;
    let mut depth = 0_usize;
    let mut in_text = false;
    let mut buffer = Vec::new();

    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(element)) => {
                depth += 1;
                if depth > MAX_DOCX_XML_DEPTH {
                    return Err(docx_xml_error("XML nesting exceeds the safety limit"));
                }
                let name = local_name(element.name().as_ref()).to_vec();
                if matches!(name.as_slice(), b"del" | b"moveFrom") {
                    deleted_depth += 1;
                } else if deleted_depth == 0 {
                    match name.as_slice() {
                        b"p" => paragraph = Some(DocxParagraph::default()),
                        b"pStyle" => {
                            if let Some(value) = word_value(&element, reader.decoder())? {
                                mark_heading(&mut paragraph, &value);
                            }
                        }
                        b"outlineLvl" => {
                            if word_value(&element, reader.decoder())?.is_some() {
                                mark_heading(&mut paragraph, "outline");
                            }
                        }
                        b"t" => in_text = true,
                        b"tab" => append_paragraph_text(&mut paragraph, "\t"),
                        b"br" | b"cr" => append_paragraph_text(&mut paragraph, "\n"),
                        _ => {}
                    }
                }
            }
            Ok(Event::Empty(element)) if deleted_depth == 0 => {
                let name = local_name(element.name().as_ref()).to_vec();
                match name.as_slice() {
                    b"pStyle" => {
                        if let Some(value) = word_value(&element, reader.decoder())? {
                            mark_heading(&mut paragraph, &value);
                        }
                    }
                    b"outlineLvl" => {
                        if word_value(&element, reader.decoder())?.is_some() {
                            mark_heading(&mut paragraph, "outline");
                        }
                    }
                    b"tab" => append_paragraph_text(&mut paragraph, "\t"),
                    b"br" | b"cr" => append_paragraph_text(&mut paragraph, "\n"),
                    _ => {}
                }
            }
            Ok(Event::End(element)) => {
                let name = local_name(element.name().as_ref()).to_vec();
                if matches!(name.as_slice(), b"del" | b"moveFrom") && deleted_depth > 0 {
                    deleted_depth -= 1;
                } else if deleted_depth == 0 {
                    match name.as_slice() {
                        b"t" => in_text = false,
                        b"p" => {
                            if let Some(paragraph) = paragraph.take() {
                                let text = paragraph.text.trim().to_owned();
                                if !text.is_empty() {
                                    if paragraph.is_heading {
                                        current_section = Some(Arc::from(text.as_str()));
                                    }
                                    blocks.push(RawBlock {
                                        text,
                                        page_number: None,
                                        section_title: current_section.clone(),
                                    });
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if depth == 0 {
                    return Err(docx_xml_error("XML contains an unmatched closing element"));
                }
                depth -= 1;
            }
            Ok(Event::Text(event)) if deleted_depth == 0 && in_text => {
                let decoded = event
                    .xml10_content()
                    .map_err(|error| docx_xml_error(&error.to_string()))?;
                let unescaped = quick_xml::escape::unescape(&decoded)
                    .map_err(|error| docx_xml_error(&error.to_string()))?;
                append_paragraph_text(&mut paragraph, &unescaped);
            }
            Ok(Event::CData(event)) if deleted_depth == 0 && in_text => {
                let decoded = event
                    .decode()
                    .map_err(|error| docx_xml_error(&error.to_string()))?;
                append_paragraph_text(&mut paragraph, &decoded);
            }
            Ok(Event::GeneralRef(event)) if deleted_depth == 0 => {
                let character = match event
                    .resolve_char_ref()
                    .map_err(|error| docx_xml_error(&error.to_string()))?
                {
                    Some(character) => character,
                    None => match event
                        .decode()
                        .map_err(|error| docx_xml_error(&error.to_string()))?
                        .as_ref()
                    {
                        "amp" => '&',
                        "apos" => '\'',
                        "gt" => '>',
                        "lt" => '<',
                        "quot" => '"',
                        _ => {
                            return Err(docx_xml_error(
                                "undefined or unsupported XML entity reference",
                            ));
                        }
                    },
                };
                if in_text {
                    append_paragraph_text(&mut paragraph, &character.to_string());
                }
            }
            Ok(Event::DocType(_)) => {
                return Err(docx_xml_error("DOCTYPE declarations are not supported"));
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(error) => return Err(docx_xml_error(&error.to_string())),
        }
        buffer.clear();
    }

    if depth != 0 {
        return Err(docx_xml_error("XML ended before all elements were closed"));
    }

    Ok(blocks)
}

fn local_name(name: &[u8]) -> &[u8] {
    name.rsplit(|byte| *byte == b':').next().unwrap_or(name)
}

fn word_value(
    element: &BytesStart<'_>,
    decoder: quick_xml::encoding::Decoder,
) -> Result<Option<String>, IngestionError> {
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|error| docx_xml_error(&error.to_string()))?;
        if local_name(attribute.key.as_ref()) == b"val" {
            let value = attribute
                .decode_and_unescape_value(decoder)
                .map_err(|error| docx_xml_error(&error.to_string()))?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

fn mark_heading(paragraph: &mut Option<DocxParagraph>, style: &str) {
    let style = style.to_ascii_lowercase();
    if (style.starts_with("heading") || style == "outline" || style == "title")
        && let Some(paragraph) = paragraph
    {
        paragraph.is_heading = true;
    }
}

fn append_paragraph_text(paragraph: &mut Option<DocxParagraph>, text: &str) {
    if let Some(paragraph) = paragraph {
        paragraph.text.push_str(text);
    }
}

fn docx_xml_error(reason: &str) -> IngestionError {
    IngestionError::CorruptedDocument {
        file_type: FileType::Docx,
        reason: reason.to_owned(),
    }
}
