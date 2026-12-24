use crate::Result;

pub const MESSAGE_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub struct Event {
    pub kind: String,
    pub data: String,
    pub id: Option<String>,
}

#[derive(Default)]
pub struct Decoder {
    bytes: Vec<u8>,
    event: Event,
    first_line_seen: bool,
    skip_lf: bool,
}

impl Decoder {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Event>> {
        if bytes.is_empty() {
            return Ok(Vec::new());
        }
        // CR already ended a line, even when it was the last byte of the
        // preceding HTTP chunk. Only swallow its optional LF, not another CR.
        let bytes = if std::mem::take(&mut self.skip_lf) {
            bytes.strip_prefix(b"\n").unwrap_or(bytes)
        } else {
            bytes
        };
        self.bytes.extend_from_slice(bytes);
        if self.bytes.len() + self.event.data.len() > MESSAGE_LIMIT {
            return Err("MCP event exceeds 16 MiB.".into());
        }
        let mut events = Vec::new();
        let mut consumed = 0;
        while let Some(relative) = self.bytes[consumed..]
            .iter()
            .position(|byte| matches!(byte, b'\r' | b'\n'))
        {
            let end = consumed + relative;
            let line = std::str::from_utf8(&self.bytes[consumed..end])?;
            // Wait for the complete first line so a split UTF-8 BOM is
            // recognized once, without stripping U+FEFF in later fields.
            let line = if self.first_line_seen {
                line
            } else {
                self.first_line_seen = true;
                line.strip_prefix('\u{feff}').unwrap_or(line)
            };
            consumed = end + 1;
            if self.bytes[end] == b'\r' {
                self.skip_lf = consumed == self.bytes.len();
                if self.bytes.get(consumed) == Some(&b'\n') {
                    consumed += 1;
                }
            }
            if line.is_empty() {
                if !self.event.data.is_empty() {
                    self.event.data.pop();
                    events.push(std::mem::take(&mut self.event));
                } else {
                    self.event.kind.clear();
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => self.event.kind = value.into(),
                "data" => {
                    self.event.data.push_str(value);
                    self.event.data.push('\n');
                }
                "id" if !value.contains('\0') => self.event.id = Some(value.into()),
                _ => {}
            }
        }
        self.bytes.drain(..consumed);
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bare_cr_dispatches_immediately_but_unterminated_data_does_not() {
        let mut decoder = Decoder::default();
        assert!(decoder.push(b"data: first\r").unwrap().is_empty());
        assert!(decoder.push(b"").unwrap().is_empty());
        let result = decoder.push(b"\ndata: second\r\r").unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].data, "first\nsecond");
        assert!(decoder.push(b"\ndata: incomplete\r").unwrap().is_empty());
        assert!(decoder.push(b"").unwrap().is_empty());
    }

    #[test]
    fn leading_bom_and_mixed_newlines_work_at_every_chunk_boundary() {
        let wire = concat!(
            "\u{feff}event: endpoint\rdata: /messages\r\r\n",
            "\u{feff}data: not a field\n\n",
            "data: \u{feff}中文\r\n\r\n",
        )
        .as_bytes();
        for split in 0..=wire.len() {
            let mut decoder = Decoder::default();
            let mut events = decoder.push(&wire[..split]).unwrap();
            events.extend(decoder.push(&wire[split..]).unwrap());
            assert_eq!(events.len(), 2, "split at {split}");
            assert_eq!(events[0].kind, "endpoint");
            assert_eq!(events[0].data, "/messages");
            assert_eq!(events[1].data, "\u{feff}中文");
        }
    }

    #[test]
    fn split_utf8_crlf_comments_and_multiline_events_are_preserved() {
        let wire =
            ":keepalive\r\nevent: message\r\nid: 7\r\ndata: 中文\r\ndata: next\r\n\r\n".as_bytes();
        let mut decoder = Decoder::default();
        let mut messages = Vec::new();
        for chunk in wire.chunks(1) {
            messages.extend(decoder.push(chunk).unwrap());
        }
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].data, "中文\nnext");
        assert_eq!(messages[0].kind, "message");
        assert_eq!(messages[0].id.as_deref(), Some("7"));
    }
}
