use std::ops::Range;
use std::sync::Arc;

use crate::IngestionError;
use crate::config::{ChunkingConfig, Tokenizer};
use crate::model::{Chunk, ChunkId, ChunkSourceMetadata, DocumentMetadata};
use crate::normalize::SourceSegment;

pub(crate) fn chunk_document(
    metadata: Arc<DocumentMetadata>,
    text: &str,
    segments: &[SourceSegment],
    config: &ChunkingConfig,
    tokenizer: &dyn Tokenizer,
) -> Result<Vec<Chunk>, IngestionError> {
    let mut chunks = Vec::new();
    let mut segment_index = 0;

    while segment_index < segments.len() {
        let first = &segments[segment_index];
        let mut group_end = first.end_offset;
        let mut next_segment = segment_index + 1;

        while let Some(segment) = segments.get(next_segment) {
            if segment.page_number != first.page_number
                || segment.section_title != first.section_title
            {
                break;
            }
            group_end = segment.end_offset;
            next_segment += 1;
        }

        let group_start = first.start_offset;
        let group_text = &text[group_start..group_end];
        let token_offsets = tokenizer.token_offsets(group_text);
        if token_offsets.is_empty() {
            return Err(IngestionError::InvalidTokenizerOffsets);
        }
        validate_token_offsets(group_text, &token_offsets)?;

        let mut token_start = 0;
        while token_start < token_offsets.len() {
            let token_limit = token_start
                .saturating_add(config.chunk_size_tokens)
                .min(token_offsets.len());
            let token_end = preferred_end(group_text, &token_offsets, token_start, token_limit);
            let start_offset = group_start + token_offsets[token_start].start;
            let end_offset = group_start + token_offsets[token_end - 1].end;

            chunks.push(Chunk {
                id: ChunkId::new(format!(
                    "{}:chunk:{}-{}",
                    metadata.id, start_offset, end_offset
                )),
                text: text[start_offset..end_offset].to_owned(),
                token_count: token_end - token_start,
                source: ChunkSourceMetadata {
                    document: Arc::clone(&metadata),
                    page_number: first.page_number,
                    section_title: first.section_title.clone(),
                    start_offset,
                    end_offset,
                },
            });

            if token_end == token_offsets.len() {
                break;
            }

            let actual_overlap = config.overlap_tokens.min(token_end - token_start - 1);
            token_start = token_end - actual_overlap;
        }

        segment_index = next_segment;
    }

    Ok(chunks)
}

fn validate_token_offsets(text: &str, offsets: &[Range<usize>]) -> Result<(), IngestionError> {
    let mut previous_end = 0;
    for range in offsets {
        if range.start >= range.end
            || range.start < previous_end
            || range.end > text.len()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            return Err(IngestionError::InvalidTokenizerOffsets);
        }
        previous_end = range.end;
    }
    Ok(())
}

fn preferred_end(text: &str, offsets: &[Range<usize>], start: usize, limit: usize) -> usize {
    if limit == offsets.len() {
        return limit;
    }

    let min_end = start + ((limit - start) / 2).max(1);
    (min_end + 1..=limit)
        .rev()
        .find(|&end| is_paragraph_boundary(text, offsets, end))
        .or_else(|| {
            (min_end + 1..=limit)
                .rev()
                .find(|&end| is_sentence_boundary(text, offsets, end))
        })
        .unwrap_or(limit)
}

fn is_paragraph_boundary(text: &str, offsets: &[Range<usize>], end: usize) -> bool {
    if end >= offsets.len() {
        return false;
    }
    text[offsets[end - 1].end..offsets[end].start].contains("\n\n")
}

fn is_sentence_boundary(text: &str, offsets: &[Range<usize>], end: usize) -> bool {
    if end >= offsets.len() {
        return false;
    }
    text[..offsets[end].start]
        .trim_end()
        .chars()
        .next_back()
        .is_some_and(|character| matches!(character, '.' | '!' | '?' | '…' | '。' | '！' | '？'))
}
