// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Request lines as the MCP server reads them: bytes up to a newline, at
//! most [`MAX_LINE`] of them kept. A longer line is skipped to its end and
//! reported by length; a line that is not UTF-8 is reported as such. Either
//! way the next line reads as usual, so one bad line never ends the server.

use std::io::{self, BufRead};

/// The longest request line taken: requests carry paths and short texts,
/// so even big ones are far below this.
pub const MAX_LINE: usize = 16 << 20;

/// One line of input.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Text(String),
    /// Not UTF-8: its length in bytes.
    NotUtf8(usize),
    /// Longer than the limit: its length in bytes.
    TooLong(usize),
}

/// The next line of `input` (without its newline), keeping at most `max`
/// bytes of it; `None` at the end of the input.
pub fn next(input: &mut impl BufRead, max: usize) -> io::Result<Option<Line>> {
    let mut kept = Vec::new();
    // The line's length, kept or not, and whether anything was read at all.
    let (mut len, mut read) = (0usize, false);
    loop {
        let chunk = match input.fill_buf() {
            Ok(chunk) => chunk,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if chunk.is_empty() {
            if !read {
                return Ok(None);
            }
            break;
        }
        read = true;
        let (part, used, ended) = match chunk.iter().position(|&b| b == b'\n') {
            Some(at) => (&chunk[..at], at + 1, true),
            None => (chunk, chunk.len(), false),
        };
        len += part.len();
        if len <= max {
            kept.extend_from_slice(part);
        }
        input.consume(used);
        if ended {
            break;
        }
    }
    if len > max {
        return Ok(Some(Line::TooLong(len)));
    }
    if kept.last() == Some(&b'\r') {
        kept.pop();
    }
    Ok(Some(String::from_utf8(kept).map_or_else(|e| Line::NotUtf8(e.as_bytes().len()), Line::Text)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn all(bytes: &[u8], max: usize) -> Vec<Line> {
        // A tiny buffer: lines cross many reads.
        let mut input = BufReader::with_capacity(3, bytes);
        std::iter::from_fn(|| next(&mut input, max).unwrap()).collect()
    }

    #[test]
    fn bad_lines_are_reported_and_the_next_reads_as_usual() {
        let lines = all(b"one\r\n\xff\xfe\ntoo long here\n\nlast", 8);
        assert_eq!(lines, [Line::Text("one".into()), Line::NotUtf8(2), Line::TooLong(13), Line::Text(String::new()), Line::Text("last".into())]);
        assert!(all(b"", 8).is_empty());
        assert_eq!(all(b"exactly8\n", 8), [Line::Text("exactly8".into())]);
    }
}
