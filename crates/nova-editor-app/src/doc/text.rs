// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A file's bytes as editable text and back: UTF-8 with its line ends
//! (`\r\n` files are edited with `\n` and saved with `\r\n` again), what
//! is not text refused, text that is not UTF-8 shown read-only; and the
//! indent the text uses.

use nova_syntax::Lang;
use nova_text::Rope;

/// How lines end in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Eol {
    #[default]
    Lf,
    CrLf,
}

impl Eol {
    pub fn label(self) -> &'static str {
        match self {
            Eol::Lf => "LF",
            Eol::CrLf => "CRLF",
        }
    }
}

/// A file read as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// In a rope already: built where the file is read, not on the window's thread.
    pub text: Rope,
    pub eol: Eol,
    /// Not UTF-8: shown with replacement characters, never saved over.
    pub lossy: bool,
    /// It began with a UTF-8 byte order mark, which a save puts back.
    pub bom: bool,
}

/// `bytes` as text; Err when they are not text (a NUL in the first 8 KiB).
#[cfg(test)]
pub fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    decode_owned(bytes.to_vec())
}

/// `decode` of bytes read: UTF-8 becomes the text without a copy, so
/// a file costs its size once more (its rope) while it is taken in.
pub fn decode_owned(mut bytes: Vec<u8>) -> Result<Decoded, String> {
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return Err("Это не текстовый файл".into());
    }
    let bom = bytes.starts_with(b"\xEF\xBB\xBF");
    if bom {
        bytes.drain(..3);
    }
    let (text, lossy) = match String::from_utf8(bytes) {
        Ok(t) => (t, false),
        Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), true),
    };
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count();
    // Every line ending in CRLF: a Windows file, edited with \n and saved
    // as it was. A file of mixed ends keeps its \r as text, so a save
    // gives back every byte it did not change.
    if crlf > 0 && crlf == lf {
        return Ok(Decoded { text: Rope::from_str(&text.replace("\r\n", "\n")), eol: Eol::CrLf, lossy, bom });
    }
    Ok(Decoded { text: Rope::from_str(&text), eol: Eol::Lf, lossy, bom })
}

/// The bytes to save `text` as (`bom`: after a byte order mark).
pub fn encode(text: &Rope, eol: Eol, bom: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(3 + text.len_bytes() + if eol == Eol::CrLf { text.len_lines() } else { 0 });
    if bom {
        out.extend_from_slice(b"\xEF\xBB\xBF");
    }
    for chunk in text.chunks() {
        match eol {
            Eol::Lf => out.extend_from_slice(chunk.as_bytes()),
            Eol::CrLf => out.extend_from_slice(chunk.replace('\n', "\r\n").as_bytes()),
        }
    }
    out
}

/// What one step of indent is in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indent {
    Tabs,
    Spaces(usize),
}

impl Indent {
    /// What Tab types.
    pub fn unit(self) -> String {
        match self {
            Indent::Tabs => "\t".into(),
            Indent::Spaces(n) => " ".repeat(n),
        }
    }

    pub fn label(self) -> String {
        match self {
            Indent::Tabs => "Табуляция".into(),
            Indent::Spaces(n) => format!("Пробелы: {n}"),
        }
    }
}

/// The indent most of the file's indented lines use (of its first
/// lines); four spaces when it has none.
pub fn indent_of(text: &str, lang: Option<Lang>) -> Indent {
    let (mut tabs, mut spaces, mut twos) = (0usize, 0usize, 0usize);
    for line in text.lines().take(5000) {
        let lead = line.len() - line.trim_start_matches(' ').len();
        if line.starts_with('\t') {
            tabs += 1;
        } else if lead > 0 && line.len() > lead {
            spaces += 1;
            if lead % 4 == 2 {
                twos += 1;
            }
        }
    }
    if tabs > spaces {
        return Indent::Tabs;
    }
    if spaces == 0 {
        // Languages whose custom is two.
        return if matches!(lang, Some(Lang::Yaml | Lang::JavaScript | Lang::TypeScript | Lang::Tsx | Lang::Json | Lang::Html | Lang::Css | Lang::Markdown)) { Indent::Spaces(2) } else { Indent::Spaces(4) };
    }
    if twos * 10 >= spaces { Indent::Spaces(2) } else { Indent::Spaces(4) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ends_come_back_as_they_were() {
        let d = decode(b"a\r\nb\r\n").unwrap();
        assert_eq!((d.text.to_string().as_str(), d.eol, d.lossy), ("a\nb\n", Eol::CrLf, false));
        assert_eq!(encode(&d.text, d.eol, d.bom), b"a\r\nb\r\n");
        let d = decode(b"\xEF\xBB\xBFplain\n").unwrap();
        assert_eq!((d.text.to_string().as_str(), d.eol, d.bom), ("plain\n", Eol::Lf, true), "the BOM is not text");
        assert_eq!(encode(&d.text, d.eol, d.bom), b"\xEF\xBB\xBFplain\n", "and comes back on a save");
        assert_eq!(encode(&Rope::from_str("x\ny"), Eol::Lf, false), b"x\ny");
        let lf = b"one\r\ntwo\nthree\n";
        let d = decode(lf).unwrap();
        assert_eq!(encode(&d.text, d.eol, d.bom), lf, "a stray CRLF in an LF file comes back byte for byte");
        assert_eq!(decode(b"one\r\ntwo\nthree\nfour\n").unwrap().eol, Eol::Lf, "a stray CRLF is kept as it is");
    }

    #[test]
    fn what_is_not_text_is_refused_or_read_only() {
        assert!(decode(b"\x7fELF\x02\x01\x00\x00").is_err());
        let d = decode(b"caf\xe9\n").unwrap();
        assert!(d.lossy && d.text.to_string().starts_with("caf"));
        assert_eq!(decode(b"").unwrap().text.len_bytes(), 0);
    }

    #[test]
    fn the_indent_is_what_the_file_uses() {
        assert_eq!(indent_of("fn a() {\n\tb();\n}\n", Some(Lang::Rust)), Indent::Tabs);
        assert_eq!(indent_of("a:\n  b: 1\n  c:\n    d: 2\n", Some(Lang::Yaml)), Indent::Spaces(2));
        assert_eq!(indent_of("fn a() {\n    b();\n        c();\n}\n", Some(Lang::Rust)), Indent::Spaces(4));
        assert_eq!(indent_of("", Some(Lang::Rust)), Indent::Spaces(4));
        assert_eq!(indent_of("", Some(Lang::Json)), Indent::Spaces(2));
        assert_eq!(Indent::Spaces(2).unit(), "  ");
    }
}
