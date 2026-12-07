use std::sync::Arc;

use crate::extract::RawBlock;

#[derive(Clone, Debug)]
pub(crate) struct SourceSegment {
    pub start_offset: usize,
    pub end_offset: usize,
    pub page_number: Option<u32>,
    pub section_title: Option<Arc<str>>,
}

pub(crate) fn normalize_blocks(blocks: Vec<RawBlock>) -> (String, Vec<SourceSegment>) {
    let mut text = String::new();
    let mut segments: Vec<SourceSegment> = Vec::new();

    for block in blocks {
        let normalized = block.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.is_empty() {
            continue;
        }

        if !text.is_empty() {
            text.push_str("\n\n");
        }
        let start_offset = text.len();
        text.push_str(&normalized);
        let end_offset = text.len();
        segments.push(SourceSegment {
            start_offset,
            end_offset,
            page_number: block.page_number,
            section_title: block.section_title,
        });
    }

    (text, segments)
}
