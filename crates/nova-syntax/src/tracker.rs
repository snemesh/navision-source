// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A big text's syntax kept up to date as it is edited, as Helix and Zed
//! keep it: the tree lives on between edits, each edit moves it
//! (`Tree::edit`) and only what changed is parsed again — milliseconds,
//! whatever the size. Colours are found only for the lines asked for
//! (those on screen and around), by the language's query run over that
//! part of the tree; languages inside it (code blocks in Markdown, CSS
//! and JS in HTML) are highlighted where they show.

use crate::config::{sources, Sources};
use crate::highlight::{highlight, Highlights, Runs};
use crate::kind::{Kind, NAMES};
use crate::lang::Lang;
use nova_text::{Edit, Rope};
use std::ops::Range;
use std::sync::atomic::AtomicUsize;
use std::sync::OnceLock;
use tree_sitter::{InputEdit, Node, Parser, Point, Query, QueryCursor, StreamingIterator, Tree};

/// A language's queries for parts of a tree.
struct Queries {
    highlights: Query,
    /// Per capture of `highlights`: its kind, None for what stays as it is.
    kinds: Vec<Option<Kind>>,
    injections: Option<Query>,
}

static QUERIES: [OnceLock<Option<Queries>>; 18] = [const { OnceLock::new() }; 18];

fn queries(lang: Lang) -> Option<&'static Queries> {
    let i = Lang::ALL.iter().position(|l| *l == lang)?;
    QUERIES[i]
        .get_or_init(|| {
            let Sources { language, highlights, injections, .. } = sources(lang);
            let highlights = Query::new(&language, &highlights).ok()?;
            let kinds = highlights.capture_names().iter().map(|n| kind_of_name(n)).collect();
            let injections = (!injections.is_empty()).then(|| Query::new(&language, &injections).ok()).flatten();
            Some(Queries { highlights, kinds, injections })
        })
        .as_ref()
}

/// The kind of a capture name: its longest known start; plain kinds and
/// unknown names change nothing.
fn kind_of_name(name: &str) -> Option<Kind> {
    let best = NAMES
        .iter()
        .filter(|(n, _)| name == *n || (name.starts_with(n) && name.as_bytes().get(n.len()) == Some(&b'.')))
        .max_by_key(|(n, _)| n.len())?;
    (best.1 != Kind::Plain).then_some(best.1)
}

/// One text's tree, kept up to date.
pub struct Tracker {
    lang: Lang,
    parser: Parser,
    tree: Option<Tree>,
    rev: u64,
}

impl Tracker {
    /// None for a language whose grammar does not load.
    pub fn new(lang: Lang) -> Option<Self> {
        let mut parser = Parser::new();
        parser.set_language(&sources(lang).language).ok()?;
        Some(Self { lang, parser, tree: None, rev: 0 })
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// The revision the tree is of.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Bring the tree to `rope`, the text at revision `rev`: from the tree
    /// of revision `base` moved by `edits` when that is the tree kept,
    /// else parsed afresh.
    pub fn update(&mut self, rope: &Rope, rev: u64, base: u64, edits: Option<&[Edit]>) {
        let old = match (self.tree.take(), edits) {
            (Some(mut tree), Some(edits)) if base == self.rev => {
                for e in edits {
                    tree.edit(&input_edit(e));
                }
                Some(tree)
            }
            _ => None,
        };
        let mut read = |byte: usize, _: Point| -> &[u8] {
            if byte >= rope.len_bytes() {
                return &[];
            }
            let (chunk, start, _, _) = rope.chunk_at_byte(byte);
            &chunk.as_bytes()[byte - start..]
        };
        self.tree = self.parser.parse_with_options(&mut read, old.as_ref(), None);
        self.rev = rev;
    }

    /// The colours of `lines` of `rope` (the text the tree is of).
    pub fn highlight_lines(&self, rope: &Rope, lines: Range<usize>, cancel: Option<&AtomicUsize>) -> Highlights {
        let lines = lines.start.min(rope.len_lines())..lines.end.min(rope.len_lines());
        let from = rope.line_to_byte(lines.start);
        let to = if lines.end >= rope.len_lines() { rope.len_bytes() } else { rope.line_to_byte(lines.end) };
        let mut paint = vec![Kind::Plain; to - from];
        if let (Some(tree), Some(q)) = (self.tree.as_ref(), queries(self.lang)) {
            let text = |node: Node| rope.byte_slice(node.byte_range()).chunks().map(str::as_bytes).collect::<Vec<_>>().into_iter();
            let mut cursor = QueryCursor::new();
            cursor.set_byte_range(from..to);
            let mut caps = cursor.captures(&q.highlights, tree.root_node(), text);
            while let Some((m, i)) = caps.next() {
                let cap = m.captures[*i];
                if let Some(Some(kind)) = q.kinds.get(cap.index as usize) {
                    fill(&mut paint, from, cap.node.byte_range(), *kind);
                }
            }
            if let Some(inj) = &q.injections {
                inject(&mut paint, from, rope, tree, inj, cancel);
            }
        }
        Highlights { start: lines.start, lines: runs(rope, from, lines, &paint) }
    }
}

/// Paint `range` (bytes of the text) with `kind` where it meets the window.
fn fill(paint: &mut [Kind], from: usize, range: Range<usize>, kind: Kind) {
    let a = range.start.max(from) - from;
    let z = range.end.min(from + paint.len()).saturating_sub(from);
    if a < z {
        paint[a..z].fill(kind);
    }
}

/// The languages inside the window's part of the tree, highlighted where
/// they show and painted over it.
fn inject(paint: &mut [Kind], from: usize, rope: &Rope, tree: &Tree, q: &Query, cancel: Option<&AtomicUsize>) {
    let (content, language) = (q.capture_index_for_name("injection.content"), q.capture_index_for_name("injection.language"));
    let text = |node: Node| rope.byte_slice(node.byte_range()).chunks().map(str::as_bytes).collect::<Vec<_>>().into_iter();
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(from..from + paint.len());
    let mut matches = cursor.matches(q, tree.root_node(), text);
    let mut found = Vec::new();
    while let Some(m) = matches.next() {
        let set = q.property_settings(m.pattern_index).iter().find(|p| &*p.key == "injection.language").and_then(|p| p.value.as_deref().map(str::to_string));
        let named = m.captures.iter().find(|c| Some(c.index) == language).map(|c| rope.byte_slice(c.node.byte_range()).to_string());
        let Some(lang) = set.or(named).as_deref().and_then(Lang::from_word) else { continue };
        for c in m.captures.iter().filter(|c| Some(c.index) == content) {
            found.push((c.node.byte_range(), lang));
        }
    }
    for (range, lang) in found {
        let src = rope.byte_slice(range.clone()).to_string();
        let Some(h) = highlight(lang, &src, cancel) else { continue };
        let mut at = range.start;
        for (line, runs) in src.split('\n').zip(&h.lines) {
            for (k, &(start, kind)) in runs.iter().enumerate() {
                let end = runs.get(k + 1).map_or(line.len(), |r| r.0);
                if kind != Kind::Plain {
                    fill(paint, from, at + start..at + end, kind);
                }
            }
            at += line.len() + 1;
        }
    }
}

/// Runs per line from the painted window.
fn runs(rope: &Rope, from: usize, lines: Range<usize>, paint: &[Kind]) -> Vec<Runs> {
    lines
        .map(|n| {
            let a = rope.line_to_byte(n) - from;
            let z = if n + 1 < rope.len_lines() { rope.line_to_byte(n + 1) - from } else { paint.len() };
            let mut out: Runs = Vec::new();
            for (i, &k) in paint[a..z].iter().enumerate() {
                if out.last().is_none_or(|r| r.1 != k) {
                    out.push((i, k));
                }
            }
            out
        })
        .collect()
}

fn input_edit(e: &Edit) -> InputEdit {
    let p = |(row, column): (usize, usize)| Point { row, column };
    InputEdit {
        start_byte: e.start,
        old_end_byte: e.old_end,
        new_end_byte: e.new_end,
        start_position: p(e.start_point),
        old_end_position: p(e.old_end_point),
        new_end_position: p(e.new_end_point),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_text::Buffer;

    fn kinds(h: &Highlights, rope: &Rope, line: usize) -> Vec<(String, Kind)> {
        let text = rope.line(line).to_string();
        let text = text.trim_end_matches('\n');
        let runs = &h.lines[line - h.start];
        runs.iter()
            .enumerate()
            .map(|(i, &(at, k))| (text[at.min(text.len())..runs.get(i + 1).map_or(text.len(), |r| r.0.min(text.len()))].to_string(), k))
            .filter(|(t, _)| !t.trim().is_empty())
            .collect()
    }

    #[test]
    fn edits_move_the_tree_and_only_the_lines_asked_for_are_coloured() {
        let src: String = (0..2000).map(|i| format!("fn f{i}() {{ let x = {i}; }}\n")).collect();
        let mut b = Buffer::new(&src);
        let mut t = Tracker::new(Lang::Rust).unwrap();
        t.update(b.rope(), b.revision(), 0, None);
        let h = t.highlight_lines(b.rope(), 1000..1003, None);
        assert_eq!((h.start, h.lines.len()), (1000, 3));
        assert!(kinds(&h, b.rope(), 1000).iter().any(|(s, k)| s == "let" && *k == Kind::Keyword));
        let base = b.revision();
        b.edit(b.line_start(1000)..b.line_start(1000) + 2, "// ");
        t.update(b.rope(), b.revision(), base, b.edits_since(base).as_deref());
        let h = t.highlight_lines(b.rope(), 1000..1001, None);
        assert_eq!(kinds(&h, b.rope(), 1000)[0].1, Kind::Comment, "the edited line, parsed again: {:?}", kinds(&h, b.rope(), 1000));
        let h = t.highlight_lines(b.rope(), 1999..2005, None);
        assert_eq!(h.lines.len(), 2, "the lines there are (the last one is empty)");
    }

    #[test]
    fn languages_inside_show_where_they_are() {
        let md = "# Title\n\nSome **bold** text.\n\n```rust\nlet x = 1;\n```\n";
        let rope = Rope::from_str(md);
        let mut t = Tracker::new(Lang::Markdown).unwrap();
        t.update(&rope, 1, 0, None);
        let h = t.highlight_lines(&rope, 0..7, None);
        assert!(kinds(&h, &rope, 0).iter().any(|(s, k)| s.contains("Title") && *k == Kind::Heading), "{:?}", kinds(&h, &rope, 0));
        assert!(kinds(&h, &rope, 2).iter().any(|(s, k)| s.contains("bold") && *k == Kind::Strong), "{:?}", kinds(&h, &rope, 2));
        assert!(kinds(&h, &rope, 5).iter().any(|(s, k)| s == "let" && *k == Kind::Keyword), "{:?}", kinds(&h, &rope, 5));
    }

    #[test]
    fn capture_names_fold_into_kinds() {
        assert_eq!(kind_of_name("function.method"), Some(Kind::Function));
        assert_eq!(kind_of_name("string.special.key"), Some(Kind::Property));
        assert_eq!(kind_of_name("variable"), None, "plain changes nothing");
        assert_eq!(kind_of_name("functional"), None, "a start is a whole part");
    }
}
