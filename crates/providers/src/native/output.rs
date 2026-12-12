use encoding_rs::{Decoder, UTF_8};

// Token boundaries can split both Unicode scalars and Qwen reasoning delimiters.
pub(super) struct OutputDecoder {
    utf8: Decoder,
    pending: String,
    reasoning: bool,
}

impl Default for OutputDecoder {
    fn default() -> Self {
        Self {
            utf8: UTF_8.new_decoder_without_bom_handling(),
            pending: String::new(),
            reasoning: false,
        }
    }
}

impl OutputDecoder {
    pub(super) fn push(&mut self, bytes: &[u8]) -> String {
        self.decode(bytes, false)
    }

    pub(super) fn finish(&mut self) -> String {
        self.decode(&[], true)
    }

    fn decode(&mut self, bytes: &[u8], last: bool) -> String {
        self.pending.reserve(bytes.len() * 3 + 8);
        let _ = self.utf8.decode_to_string(bytes, &mut self.pending, last);
        let mut output = String::new();
        loop {
            let marker = if self.reasoning {
                "</think>"
            } else {
                "<think>"
            };
            if let Some(index) = self.pending.find(marker) {
                if !self.reasoning {
                    output.push_str(&self.pending[..index]);
                }
                self.pending.drain(..index + marker.len());
                self.reasoning = !self.reasoning;
                continue;
            }
            let keep = if last {
                0
            } else {
                (1..marker.len())
                    .rev()
                    .find(|&size| self.pending.ends_with(&marker[..size]))
                    .unwrap_or(0)
            };
            let consumed = self.pending.len() - keep;
            if !self.reasoning {
                output.push_str(&self.pending[..consumed]);
            }
            self.pending.drain(..consumed);
            return output;
        }
    }
}
