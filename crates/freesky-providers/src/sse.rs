//! Byte-oriented Server-Sent Events parser.
//!
//! Buffers raw bytes until a line delimiter arrives so multi-byte UTF-8
//! characters split across arbitrary network chunks decode cleanly.

use freesky_api::model::ModelError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

#[derive(Debug, Default)]
pub(crate) struct SseParser {
    line_buf: Vec<u8>,
    event: Option<String>,
    data_lines: Vec<String>,
    saw_cr: bool,
}

impl SseParser {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, ModelError> {
        let mut events = Vec::new();
        for &byte in chunk {
            if self.saw_cr {
                self.saw_cr = false;
                if byte == b'\n' {
                    continue;
                }
            }
            match byte {
                b'\n' => {
                    if let Some(ev) = self.complete_line()? {
                        events.push(ev);
                    }
                }
                b'\r' => {
                    self.saw_cr = true;
                    if let Some(ev) = self.complete_line()? {
                        events.push(ev);
                    }
                }
                _ => self.line_buf.push(byte),
            }
        }
        Ok(events)
    }

    pub(crate) fn finish(&mut self) -> Result<Option<SseEvent>, ModelError> {
        if !self.line_buf.is_empty() {
            let _ = self.complete_line()?;
        }
        Ok(self.flush_event())
    }

    fn complete_line(&mut self) -> Result<Option<SseEvent>, ModelError> {
        let line_bytes = std::mem::take(&mut self.line_buf);
        if line_bytes.is_empty() {
            return Ok(self.flush_event());
        }
        let line = std::str::from_utf8(&line_bytes)
            .map_err(|_| ModelError::Protocol("invalid UTF-8 in event stream".into()))?;

        // Lines starting with ':' are SSE comments / keepalives.
        if line.starts_with(':') {
            return Ok(None);
        }

        let (field, value) = match line.split_once(':') {
            Some((f, rest)) => (f, rest.strip_prefix(' ').unwrap_or(rest)),
            None => (line, ""),
        };

        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => self.data_lines.push(value.to_string()),
            _ => {}
        }
        Ok(None)
    }

    fn flush_event(&mut self) -> Option<SseEvent> {
        let event = self.event.take();
        if self.data_lines.is_empty() {
            return None;
        }
        let data = self.data_lines.join("\n");
        self.data_lines.clear();
        Some(SseEvent { event, data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_inside_utf8_and_crlf() {
        let raw = "event: delta\r\ndata: {\"text\":\"héllo 🚀\"}\r\n\r\n";
        let bytes = raw.as_bytes();
        let mut parser = SseParser::new();
        let mut out = Vec::new();
        // Feed 1 byte at a time to exercise every UTF-8 and CRLF boundary.
        for b in bytes {
            out.extend(parser.push(&[*b]).unwrap());
        }
        if let Some(ev) = parser.finish().unwrap() {
            out.push(ev);
        }
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].event.as_deref(), Some("delta"));
        assert_eq!(out[0].data, "{\"text\":\"héllo 🚀\"}");
    }

    #[test]
    fn joins_multiline_data_and_ignores_comments() {
        let raw = ": ping\n\ndata: line1\ndata: line2\n\n";
        let mut parser = SseParser::new();
        let out = parser.push(raw.as_bytes()).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].event, None);
        assert_eq!(out[0].data, "line1\nline2");
    }
}
