// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! ⇧⌘I (⌥⌘L, ⇧⌥F): the document formatted by its language's formatter (`nova-format`)
//! on a worker of its own — an installed formatter is a process that may
//! take a while, and saves must not wait behind it. The answer is the
//! part that changed (what the texts share at both ends is kept), put in
//! as one step of undo with the caret on its line and column; an answer
//! for a text edited since is dropped.

use crate::doc::text::Indent;
use nova_format::{Stop, Style};
use nova_syntax::Lang;
use nova_text::{Buffer, Rope};
use std::ops::Range;
use std::path::PathBuf;

pub struct Job {
    pub id: u64,
    pub rev: u64,
    pub lang: Lang,
    pub text: Rope,
    pub path: Option<PathBuf>,
    pub style: Style,
    /// The window's way to end it (Esc, the tab closed).
    pub stop: Stop,
}

pub struct Done {
    pub id: u64,
    pub rev: u64,
    /// The part of the old text to replace and by what; None: formatted
    /// already. Err: why it could not be formatted.
    pub result: Result<Option<(Range<usize>, String)>, String>,
}

/// The style a document is formatted with: its own indent.
pub fn style(indent: Indent) -> Style {
    match indent {
        Indent::Tabs => Style { indent: 4, tabs: true, width: 100 },
        Indent::Spaces(n) => Style { indent: n, tabs: false, width: 100 },
    }
}

pub fn run(job: Job) -> Done {
    let old = job.text.to_string();
    let result = nova_format::format(job.lang, &old, job.path.as_deref(), &job.style, &job.stop).map(|new| change(&old, &new));
    Done { id: job.id, rev: job.rev, result }
}

/// The smallest replacement that makes `old` into `new`: what lies between
/// the ends they share (on letter boundaries). None when they are the same.
pub fn change(old: &str, new: &str) -> Option<(Range<usize>, String)> {
    if old == new {
        return None;
    }
    let mut a = old.bytes().zip(new.bytes()).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(a) || !new.is_char_boundary(a) {
        a -= 1;
    }
    let max = old.len().min(new.len()) - a;
    let mut z = old.bytes().rev().zip(new.bytes().rev()).take(max).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(old.len() - z) || !new.is_char_boundary(new.len() - z) {
        z -= 1;
    }
    Some((a..old.len() - z, new[a..new.len() - z].to_string()))
}

/// Put the change into `buf` as one step; the caret stays on its line and
/// column (as near as they still are).
pub fn apply(buf: &mut Buffer, range: Range<usize>, with: String) {
    let caret = buf.caret();
    let line = buf.line_of(caret);
    let col = buf.rope().byte_slice(buf.line_start(line)..caret).len_chars();
    buf.edit_many(vec![(range, with)], 0..0);
    let line = line.min(buf.lines().saturating_sub(1));
    let r = buf.line_range(line);
    let at = buf.rope().byte_slice(r.clone()).chars().take(col).map(char::len_utf8).sum::<usize>();
    buf.place(r.start + at, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_replaced() {
        assert_eq!(change("{\"a\":1}", "{ \"a\": 1 }"), Some((1..6, " \"a\": 1 ".into())));
        assert_eq!(change("same", "same"), None);
        assert_eq!(change("aжb", "aзb"), Some((1..3, "з".into())), "on letter boundaries");
        assert_eq!(change("ab", "abc"), Some((2..2, "c".into())));
    }

    #[test]
    fn a_format_is_one_step_and_the_caret_keeps_its_place() {
        let mut b = Buffer::new("fn main(){\nlet x=1;\n}");
        b.place(13, false);
        let job = Job { id: 1, rev: b.revision(), lang: Lang::Json, text: b.snapshot(), path: None, style: Style::default(), stop: Stop::default() };
        assert!(run(job).result.is_err(), "not JSON: says why");
        let (range, with) = change(&b.text(), "fn main() {\n    let x = 1;\n}\n").unwrap();
        apply(&mut b, range, with);
        assert_eq!(b.text(), "fn main() {\n    let x = 1;\n}\n");
        assert_eq!(b.line_col_for_test(), (1, 2), "line 2, column 3 as before");
        b.undo();
        assert_eq!(b.text(), "fn main(){\nlet x=1;\n}");
    }

    trait LineCol {
        fn line_col_for_test(&self) -> (usize, usize);
    }

    impl LineCol for Buffer {
        fn line_col_for_test(&self) -> (usize, usize) {
            let line = self.line_of(self.caret());
            (line, self.caret() - self.line_start(line))
        }
    }
}
