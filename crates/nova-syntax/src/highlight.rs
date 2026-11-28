// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A text highlighted: tree-sitter-highlight's events — with the
//! languages inside the language (CSS and JS in HTML, code blocks and
//! inline text in Markdown) — laid out as runs of kinds per line, the
//! form a window draws rows from. Each thread keeps its own highlighter;
//! a pass can be cancelled when a newer text supersedes it.

use crate::config::config;
use crate::kind::{Kind, NAMES};
use crate::lang::Lang;
use std::cell::RefCell;
use std::sync::atomic::AtomicUsize;
use tree_sitter_highlight::{HighlightEvent, Highlighter};

/// Runs of a line: where each starts (a byte of the line) and its kind,
/// in order from 0.
pub type Runs = Vec<(usize, Kind)>;

/// A text highlighted: runs per line (the lines between `\n`s), from
/// line `start` (0 for a whole text).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Highlights {
    pub start: usize,
    pub lines: Vec<Runs>,
}

impl Highlights {
    /// The runs of line `n`, if they were found.
    pub fn line(&self, n: usize) -> Option<&Runs> {
        self.lines.get(n.checked_sub(self.start)?)
    }
}

thread_local! {
    static HIGHLIGHTER: RefCell<Highlighter> = RefCell::new(Highlighter::new());
}

/// `source` in `lang`; None when the language does not load or `cancel`
/// was set (a newer text is on its way).
pub fn highlight(lang: Lang, source: &str, cancel: Option<&AtomicUsize>) -> Option<Highlights> {
    let cfg = config(lang)?;
    HIGHLIGHTER.with_borrow_mut(|h| {
        let events = h.highlight(cfg, source.as_bytes(), cancel, |name| Lang::from_word(name).and_then(config)).ok()?;
        let mut out = Lines::new();
        let mut stack: Vec<Kind> = Vec::new();
        for event in events {
            match event.ok()? {
                HighlightEvent::HighlightStart(h) => stack.push(NAMES.get(h.0).map_or(Kind::Plain, |n| n.1)),
                HighlightEvent::HighlightEnd => {
                    stack.pop();
                }
                HighlightEvent::Source { start, end } => out.span(&source[start..end], kind_of(&stack)),
            }
        }
        Some(out.finish(source))
    })
}

/// The kind a stack of captures gives: the innermost one that is not
/// plain (an injected block keeps its own colours, a plain variable
/// inside a string stays a string).
fn kind_of(stack: &[Kind]) -> Kind {
    stack.iter().rev().copied().find(|k| *k != Kind::Plain).unwrap_or(Kind::Plain)
}

/// Runs being laid out line by line.
struct Lines {
    lines: Vec<Runs>,
    cur: Runs,
    /// Bytes of the current line so far.
    at: usize,
}

impl Lines {
    fn new() -> Self {
        Self { lines: Vec::new(), cur: Vec::new(), at: 0 }
    }

    fn span(&mut self, text: &str, kind: Kind) {
        let mut parts = text.split('\n');
        if let Some(first) = parts.next() {
            self.put(first.len(), kind);
        }
        for part in parts {
            self.lines.push(std::mem::take(&mut self.cur));
            self.at = 0;
            self.put(part.len(), kind);
        }
    }

    fn put(&mut self, len: usize, kind: Kind) {
        if len == 0 {
            return;
        }
        match self.cur.last() {
            Some(&(_, k)) if k == kind => {}
            _ => self.cur.push((self.at, kind)),
        }
        self.at += len;
    }

    fn finish(mut self, source: &str) -> Highlights {
        self.lines.push(self.cur);
        // Every line of the text has its runs, empty ones too.
        let want = source.matches('\n').count() + 1;
        self.lines.resize(want, Vec::new());
        Highlights { start: 0, lines: self.lines }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds_of(lang: Lang, src: &str, line: usize) -> Vec<(String, Kind)> {
        let h = highlight(lang, src, None).unwrap();
        let text = src.split('\n').nth(line).unwrap();
        let runs = &h.lines[line];
        runs.iter()
            .enumerate()
            .map(|(i, &(at, k))| {
                let end = runs.get(i + 1).map_or(text.len(), |r| r.0);
                (text[at..end].to_string(), k)
            })
            .filter(|(t, _)| !t.trim().is_empty())
            .collect()
    }

    fn has(v: &[(String, Kind)], text: &str, kind: Kind) -> bool {
        v.iter().any(|(t, k)| t.trim() == text && *k == kind)
    }

    #[test]
    fn rust_by_its_grammar() {
        let v = kinds_of(Lang::Rust, "fn main() {\n    let s = \"hi\\n\"; // done\n}\n", 1);
        assert!(has(&v, "let", Kind::Keyword) && has(&v, "// done", Kind::Comment), "{v:?}");
        assert!(v.iter().any(|(t, k)| t.contains("hi") && *k == Kind::Str), "{v:?}");
        let v = kinds_of(Lang::Rust, "fn main() {}", 0);
        assert!(has(&v, "main", Kind::Function), "{v:?}");
    }

    #[test]
    fn html_colours_its_css_and_script() {
        let src = "<style>body { color: red; }</style>\n<script>const x = 42;</script>\n";
        let css = kinds_of(Lang::Html, src, 0);
        assert!(has(&css, "style", Kind::Tag) && has(&css, "color", Kind::Property), "{css:?}");
        let js = kinds_of(Lang::Html, src, 1);
        assert!(has(&js, "const", Kind::Keyword) && has(&js, "42", Kind::Number), "{js:?}");
    }

    #[test]
    fn markdown_headings_emphasis_code_and_fenced_blocks() {
        let src = "# Заголовок\n\nText **bold** and *it* with `code` and [link](https://x.org).\n\n```rust\nfn x() {}\n```\n";
        let h = kinds_of(Lang::Markdown, src, 0);
        assert!(h.iter().any(|(t, k)| t.contains("Заголовок") && *k == Kind::Heading), "{h:?}");
        let p = kinds_of(Lang::Markdown, src, 2);
        assert!(p.iter().any(|(t, k)| t.contains("bold") && *k == Kind::Strong), "{p:?}");
        assert!(p.iter().any(|(t, k)| t.contains("it") && *k == Kind::Emphasis), "{p:?}");
        assert!(p.iter().any(|(t, k)| t.contains("code") && *k == Kind::Code), "{p:?}");
        assert!(p.iter().any(|(t, k)| t.contains("x.org") && *k == Kind::Link), "{p:?}");
        let code = kinds_of(Lang::Markdown, src, 5);
        assert!(has(&code, "fn", Kind::Keyword), "the fenced Rust: {code:?}");
    }

    #[test]
    fn json_yaml_toml_and_diffs() {
        let v = kinds_of(Lang::Json, "{\"key\": [1, true, \"v\"]}", 0);
        assert!(v.iter().any(|(t, k)| t.contains("key") && *k == Kind::Property) && has(&v, "1", Kind::Number), "{v:?}");
        let v = kinds_of(Lang::Yaml, "name: build  # c", 0);
        assert!(has(&v, "name", Kind::Property) && has(&v, "# c", Kind::Comment), "{v:?}");
        let v = kinds_of(Lang::Toml, "dep = { path = \"../x\" }", 0);
        assert!(has(&v, "path", Kind::Property) && v.iter().any(|(t, k)| t.contains("../x") && *k == Kind::Str), "inline tables too: {v:?}");
        let d = "--- a\n+++ b\n@@ -1 +1 @@\n-old\n+new\n";
        assert!(has(&kinds_of(Lang::Diff, d, 3), "-old", Kind::Removed) && has(&kinds_of(Lang::Diff, d, 4), "+new", Kind::Added));
    }

    #[test]
    fn every_line_has_runs_and_a_cancelled_pass_gives_none() {
        let h = highlight(Lang::Python, "a = 1\n\n\n", None).unwrap();
        assert_eq!(h.lines.len(), 4);
        let cancel = AtomicUsize::new(1);
        let long: String = "x = 1\n".repeat(20000);
        assert!(highlight(Lang::Python, &long, Some(&cancel)).is_none());
    }
}
