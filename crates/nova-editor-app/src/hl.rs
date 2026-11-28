// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Highlighting the document shown, on the worker (`worker`, latest job
//! only), by tree-sitter (`nova-syntax`). A text up to [`WHOLE`] is
//! highlighted whole, languages inside it included; a bigger one keeps
//! its tree on the worker between jobs (`nova_syntax::Tracker`): a job
//! brings the edits since the tree's revision, only what they changed is
//! parsed again, and only the lines around the screen are coloured. A job
//! a newer one supersedes is cancelled. Until the answer comes, the
//! window draws with the runs of an earlier revision ([`runs_on`] keeps
//! them inside the line as it is now).

use nova_syntax::{Highlights, Kind, Lang, Runs, Tracker};
use nova_text::{Edit, Rope};
use std::ops::Range;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

/// Texts up to this size are highlighted whole.
pub const WHOLE: usize = 256 << 10;
/// Texts bigger than this are not highlighted at all: tree-sitter parsed
/// 100 MB of Rust for 49 s on the worker (measured, `bench.rs`) and keeps
/// a tree many times the text's size, for what nobody reads as code
/// (logs, dumps, generated data); VS Code does not tokenize a model over
/// 20 MB either (`TextModel.LARGE_FILE_SIZE_THRESHOLD`). The text shows plain; editing,
/// finding and saving are the same.
pub const MAX: usize = 16 << 20;
/// Trees kept on the worker (one a big document shown lately).
const TREES: usize = 6;

pub struct Job {
    pub id: u64,
    pub rev: u64,
    pub lang: Lang,
    /// A snapshot of the text: shares the document's rope.
    pub text: Rope,
    pub mode: Mode,
    /// Set when a newer job supersedes this one.
    pub cancel: Arc<AtomicUsize>,
}

pub enum Mode {
    Whole,
    /// The tree of revision `base` moved by `edits` (None: parse afresh),
    /// and the colours of `lines`.
    Lines { base: u64, edits: Option<Vec<Edit>>, lines: Range<usize> },
}

pub struct Done {
    pub id: u64,
    pub rev: u64,
    /// None: cancelled, or a language that does not load.
    pub runs: Option<Arc<Highlights>>,
    /// The revision of the tree kept for the document, if one is.
    pub tree: Option<u64>,
}

/// The worker's side: the trees of big documents.
#[derive(Default)]
pub struct Trees {
    kept: Mutex<Vec<(u64, Tracker)>>,
}

impl Trees {
    pub fn run(&self, job: Job) -> Done {
        let Job { id, rev, lang, text, mode, cancel } = job;
        match mode {
            Mode::Whole => {
                let runs = nova_syntax::highlight(lang, &text.to_string(), Some(&cancel)).map(Arc::new);
                Done { id, rev, runs, tree: None }
            }
            Mode::Lines { base, edits, lines } => {
                let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
                let i = match kept.iter().position(|(d, t)| *d == id && t.lang() == lang) {
                    Some(i) => i,
                    None => {
                        let Some(t) = Tracker::new(lang) else { return Done { id, rev, runs: None, tree: None } };
                        if kept.len() >= TREES {
                            kept.remove(0);
                        }
                        kept.push((id, t));
                        kept.len() - 1
                    }
                };
                let t = &mut kept[i].1;
                if t.rev() != rev || edits.is_none() {
                    t.update(&text, rev, base, edits.as_deref());
                }
                let runs = Arc::new(t.highlight_lines(&text, lines, Some(&cancel)));
                Done { id, rev, runs: Some(runs), tree: Some(rev) }
            }
        }
    }
}

/// The pieces of a row by kind: `row` is the row's text, starting at
/// byte `at` of its line; the runs as they were (maybe of an earlier
/// text) cut to the row as it is, on letter boundaries, in bytes of the
/// line. Without runs, all of it plain. Only the row is read, so a line of
/// 100 MB costs what its row on screen does.
pub fn runs_on(runs: Option<&Runs>, row: &str, at: usize) -> Vec<(usize, usize, Kind)> {
    let (from, to) = (at, at + row.len());
    let Some(runs) = runs.filter(|r| !r.is_empty()) else { return vec![(from, to, Kind::Plain)] };
    let floor = |i: usize| {
        let mut i = i.clamp(from, to) - from;
        while !row.is_char_boundary(i) {
            i -= 1;
        }
        from + i
    };
    let mut out = Vec::new();
    let first = runs.partition_point(|r| r.0 <= from).saturating_sub(1);
    for (k, &(start, kind)) in runs.iter().enumerate().skip(first) {
        if start >= to {
            break;
        }
        let end = runs.get(k + 1).map_or(to, |n| n.0);
        let (a, z) = (floor(start), floor(end));
        if a < z {
            out.push((a, z, kind));
        }
    }
    // What the old runs do not reach (the line grew) is plain.
    let reached = out.last().map_or(from, |p| p.1);
    if reached < to {
        out.push((reached, to, Kind::Plain));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_text::Buffer;

    fn job(id: u64, b: &Buffer, mode: Mode) -> Job {
        Job { id, rev: b.revision(), lang: Lang::Rust, text: b.snapshot(), mode, cancel: Arc::new(AtomicUsize::new(0)) }
    }

    #[test]
    fn small_texts_whole_big_ones_by_their_kept_tree() {
        let trees = Trees::default();
        let b = Buffer::new("fn main() {}\n");
        let done = trees.run(job(1, &b, Mode::Whole));
        assert_eq!(done.runs.unwrap().lines[0][0], (0, Kind::Keyword));
        let mut b = Buffer::new(&"let x = 1;\n".repeat(1000));
        let done = trees.run(job(2, &b, Mode::Lines { base: 0, edits: None, lines: 500..510 }));
        let h = done.runs.unwrap();
        assert_eq!((h.start, done.tree), (500, Some(b.revision())));
        assert_eq!(h.line(505).unwrap()[0], (0, Kind::Keyword));
        let base = b.revision();
        b.edit(b.line_start(505)..b.line_start(505), "// ");
        let done = trees.run(job(2, &b, Mode::Lines { base, edits: b.edits_since(base), lines: 500..510 }));
        assert_eq!(done.runs.unwrap().line(505).unwrap()[0].1, Kind::Comment, "the edit, parsed again");
    }

    #[test]
    fn old_runs_are_cut_to_the_line_as_it_is() {
        let runs: Runs = vec![(0, Kind::Keyword), (2, Kind::Plain), (3, Kind::Function)];
        assert_eq!(runs_on(Some(&runs), "fn main", 0), [(0, 2, Kind::Keyword), (2, 3, Kind::Plain), (3, 7, Kind::Function)]);
        assert_eq!(runs_on(Some(&runs), "n m", 1), [(1, 2, Kind::Keyword), (2, 3, Kind::Plain), (3, 4, Kind::Function)], "a row of the line");
        assert_eq!(runs_on(Some(&vec![(0, Kind::Str), (1, Kind::Plain)]), "жж", 0), [(0, 4, Kind::Plain)], "never inside a letter");
        assert_eq!(runs_on(None, "x", 0), [(0, 1, Kind::Plain)]);
        assert_eq!(runs_on(Some(&runs), "ai", 4), [(4, 6, Kind::Function)], "a row far into the line: its run only");
    }
}
