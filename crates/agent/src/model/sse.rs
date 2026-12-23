//! Server-sent events, decoded from bytes that may be split anywhere.

use super::http::Source;
use super::{ModelError, Result};

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Event {
    /// The `event:` field; empty when there was none.
    pub name: String,
    pub data: String,
}

pub(crate) struct Events<S> {
    source: S,
    pending: Vec<u8>,
    /// Bytes of `pending` already searched for a line end.
    searched: usize,
    after_cr: bool,
    ended: bool,
    current: Event,
    has_data: bool,
}

impl<S: Source> Events<S> {
    pub fn new(source: S) -> Events<S> {
        Events {
            source,
            pending: Vec::new(),
            searched: 0,
            after_cr: false,
            ended: false,
            current: Event::default(),
            has_data: false,
        }
    }

    /// The next event with data, or `None` at the end. An event whose last blank line is missing is
    /// still returned; a line cut off in the middle is not.
    pub fn next(&mut self) -> Result<Option<Event>> {
        loop {
            match self.line()? {
                Some(line) if line.is_empty() => {
                    let event = std::mem::take(&mut self.current);
                    if std::mem::take(&mut self.has_data) {
                        return Ok(Some(event));
                    }
                }
                Some(line) => self.field(&line),
                None => {
                    let event = std::mem::take(&mut self.current);
                    return Ok(std::mem::take(&mut self.has_data).then_some(event));
                }
            }
        }
    }

    fn field(&mut self, line: &str) {
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match name {
            "data" => {
                if self.has_data {
                    self.current.data.push('\n');
                }
                self.has_data = true;
                self.current.data.push_str(value);
            }
            "event" => value.clone_into(&mut self.current.name),
            // Comments (an empty name) keep the connection alive; ids and retry times are not used.
            _ => {}
        }
    }

    fn line(&mut self) -> Result<Option<String>> {
        loop {
            if self.after_cr && !self.pending.is_empty() {
                self.after_cr = false;
                if self.pending[0] == b'\n' {
                    self.pending.remove(0);
                }
            }
            let end = self.pending[self.searched..]
                .iter()
                .position(|b| matches!(b, b'\n' | b'\r'))
                .map(|at| at + self.searched);
            if let Some(end) = end {
                self.after_cr = self.pending[end] == b'\r';
                let mut line: Vec<u8> = self.pending.drain(..=end).collect();
                line.pop();
                self.searched = 0;
                return String::from_utf8(line)
                    .map(|text| Some(text.trim_start_matches('\u{feff}').to_owned()))
                    .map_err(|_| ModelError::Protocol("it is not text"));
            }
            self.searched = self.pending.len();
            if self.ended {
                return Ok(None);
            }
            let mut chunk = [0; 16 * 1024];
            match self.source.read(&mut chunk)? {
                0 => self.ended = true,
                n => self.pending.extend_from_slice(&chunk[..n]),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Chunks(Vec<Vec<u8>>);

    impl Source for Chunks {
        fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let chunk = self.0.remove(0);
            buffer[..chunk.len()].copy_from_slice(&chunk);
            Ok(chunk.len())
        }
    }

    fn decode(chunks: Vec<Vec<u8>>) -> Vec<(String, String)> {
        let mut events = Events::new(Chunks(chunks));
        let mut out = Vec::new();
        while let Some(event) = events.next().unwrap() {
            out.push((event.name, event.data));
        }
        out
    }

    #[test]
    fn events_are_the_same_wherever_the_bytes_are_split() {
        let text = "\u{feff}: hello\r\n\r\nevent: delta\r\ndata: {\"t\":\"é日🎬\"}\r\n\r\ndata: a\ndata:  b\n\nid: 4\ndata\n\nretry: 5\n\ndata: last\n";
        let expected = [
            ("delta", "{\"t\":\"é日🎬\"}"),
            ("", "a\n b"),
            ("", ""),
            ("", "last"),
        ]
        .map(|(name, data)| (name.to_owned(), data.to_owned()));
        let bytes = text.as_bytes();
        assert_eq!(decode(vec![bytes.to_vec()]), expected);
        assert_eq!(decode(bytes.iter().map(|b| vec![*b]).collect()), expected);
        for cut in 1..bytes.len() {
            let halves = vec![bytes[..cut].to_vec(), bytes[cut..].to_vec()];
            assert_eq!(decode(halves), expected, "cut at {cut}");
        }
        let cr_only = text.replace("\r\n", "\n").replace('\n', "\r");
        assert_eq!(decode(vec![cr_only.into_bytes()]), expected);
    }

    #[test]
    fn a_cut_off_line_is_dropped_and_bad_text_is_refused() {
        let cut = b"data: whole\n\ndata: {\"half".to_vec();
        assert_eq!(decode(vec![cut]), [(String::new(), "whole".to_owned())]);
        assert!(decode(vec![]).is_empty());
        let mut events = Events::new(Chunks(vec![b"data: \xff\n\n".to_vec()]));
        assert!(matches!(events.next(), Err(ModelError::Protocol(_))));
    }
}
