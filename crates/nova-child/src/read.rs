// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Lines off a blocking reader with a limit on their length: a peer that
//! writes without end (or a line of hundreds of megabytes) costs at most
//! the limit in memory. A longer line is skipped to its end and reported
//! ([`Line::TooLong`]), so the reader goes on with the next one; bytes that
//! are not UTF-8 are replaced, never the end of the stream.

use std::io::{self, BufRead};

/// One line read, without its newline.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Text(String),
    /// A line longer than the limit, skipped: how many bytes it had.
    TooLong(usize),
}

/// The lines of `reader`, each at most `max` bytes; ends at the end of the
/// stream or on a read error.
pub fn lines<R: BufRead>(reader: R, max: usize) -> Lines<R> {
    Lines { reader, max, buf: Vec::new() }
}

pub struct Lines<R> {
    reader: R,
    max: usize,
    buf: Vec<u8>,
}

impl<R: BufRead> Iterator for Lines<R> {
    type Item = Line;

    fn next(&mut self) -> Option<Line> {
        self.buf.clear();
        // Bytes of a line past the limit, dropped as they come.
        let mut skipped = 0usize;
        loop {
            let chunk = match self.reader.fill_buf() {
                Ok(chunk) => chunk,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            };
            if chunk.is_empty() {
                // The end: a last line without its newline still counts.
                return match (skipped, self.buf.is_empty()) {
                    (0, true) => None,
                    (0, false) => Some(Line::Text(String::from_utf8_lossy(&self.buf).into_owned())),
                    (n, _) => Some(Line::TooLong(n)),
                };
            }
            let (part, ended) = match chunk.iter().position(|&b| b == b'\n') {
                Some(end) => (&chunk[..end], Some(end + 1)),
                None => (chunk, None),
            };
            if skipped > 0 || self.buf.len() + part.len() > self.max {
                skipped += self.buf.len() + part.len();
                self.buf = Vec::new();
            } else {
                self.buf.extend_from_slice(part);
            }
            let used = ended.unwrap_or(chunk.len());
            self.reader.consume(used);
            if ended.is_some() {
                return Some(match skipped {
                    0 => Line::Text(String::from_utf8_lossy(&self.buf).into_owned()),
                    n => Line::TooLong(n),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn read(bytes: &[u8], max: usize, capacity: usize) -> Vec<Line> {
        lines(BufReader::with_capacity(capacity, bytes), max).collect()
    }

    #[test]
    fn lines_of_any_size_under_the_limit_come_whole() {
        let text = b"a\nbb\n\nlast";
        for capacity in [1, 2, 3, 64] {
            let got = read(text, 8, capacity);
            assert_eq!(got, [Line::Text("a".into()), Line::Text("bb".into()), Line::Text(String::new()), Line::Text("last".into())], "{capacity}");
        }
    }

    #[test]
    fn a_line_past_the_limit_is_skipped_and_the_next_one_read() {
        let mut text = vec![b'x'; 100];
        text.extend_from_slice(b"\nok\n");
        for capacity in [1, 7, 4096] {
            assert_eq!(read(&text, 16, capacity), [Line::TooLong(100), Line::Text("ok".into())], "{capacity}");
        }
        assert_eq!(read(&[b'y'; 16], 16, 4), [Line::Text("y".repeat(16))], "exactly the limit is fine");
        assert_eq!(read(&[b'y'; 17], 16, 4), [Line::TooLong(17)]);
    }

    #[test]
    fn bytes_that_are_not_utf8_do_not_end_the_stream() {
        assert_eq!(read(b"\xff\xfe\nnext\n", 64, 64), [Line::Text("\u{fffd}\u{fffd}".into()), Line::Text("next".into())]);
    }
}
