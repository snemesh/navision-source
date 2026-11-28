// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The bar over the text: find (⌘F) with replace (⌥⌘F), or go to a line
//! (⌘L). Its fields are `nova_edit` fields, so they edit as every NovaOS
//! field does. Matches are found again when the query, its options, the
//! document or its text changed; typing a query moves the selection to
//! the first match from where the search began, as Zed and VS Code do.
//!
//! In a big text finding takes a while (100 MB: ~50 ms), so a frame does
//! not wait for it: the search goes to a worker ([`Job`], [`run`]), the
//! frame shows the matches found last, and the answer brings the new ones
//! (and the selection on the first, if typing the query asked for it).
//! Keys that need the matches now (⌘G, Enter in the bar, replace) find
//! them at once.

use nova_edit::Field;
use nova_text::{Buffer, Query, Rope, Search};
use std::ops::Range;

/// Matches found at most: the bar then says «100000+», and Enter, ⌘G and
/// replace go through these. Why: a query like `e` in a 100 MB text has
/// tens of millions of matches, 16 bytes each, all marked on screen —
/// memory and time for a count nobody reads. «Заменить все» past it
/// replaces these, and pressing it again goes on.
pub const LIMIT: usize = 100_000;
/// Texts up to this size are searched on the window's thread: a regex
/// goes through some 2 GB/s, so this is about a millisecond, less than a
/// frame; a bigger text is searched on the worker.
pub const NOW: usize = 2 << 20;

/// What the matches are of: the document, its revision, the query.
type Key = (u64, u64, Query);

/// A search for the worker.
#[derive(Debug)]
pub struct Job {
    key: Key,
    search: Search,
    /// A snapshot of the text: shares the document's rope.
    text: Rope,
}

#[derive(Debug)]
pub struct Done {
    key: Key,
    matches: Vec<Range<usize>>,
}

/// The worker's part.
pub fn run(job: Job) -> Done {
    Done { matches: job.search.find_all(&job.text, LIMIT), key: job.key }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Find,
    /// Go to a line (`12` or `12:5`).
    Line,
}

/// Which field has the keys; None: the text has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Query,
    With,
}

#[derive(Debug, Default)]
pub struct Find {
    pub open: Option<Mode>,
    /// The replace row shows.
    pub replace: bool,
    pub query: Field,
    pub with: Field,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    pub focus: Option<Focus>,
    matches: Vec<Range<usize>>,
    /// What the matches were found for.
    key: Option<Key>,
    error: Option<String>,
    search: Option<Search>,
    /// Where the caret was when the query began to be typed.
    origin: usize,
    /// What the worker is finding.
    pending: Option<Key>,
    /// A search for the worker, for the window to send.
    pub ask: Option<Job>,
    /// The query was typed while its matches were being found: the first
    /// is selected once they come.
    aim: bool,
}

impl Find {
    /// ⌘F (⌥⌘F: with replace), the query from `selected` if it is one line.
    pub fn show(&mut self, replace: bool, selected: Option<String>, caret: usize) {
        self.open = Some(Mode::Find);
        self.replace |= replace;
        if let Some(s) = selected.filter(|s| !s.contains('\n') && !s.is_empty()) {
            self.query = Field::new(&s);
        }
        self.query.select_all();
        self.focus = Some(if replace && !self.query.is_empty() { Focus::With } else { Focus::Query });
        self.origin = caret;
    }

    /// ⌘L.
    pub fn go_to(&mut self) {
        self.open = Some(Mode::Line);
        self.focus = Some(Focus::Query);
        self.query = Field::new("");
    }

    pub fn close(&mut self) {
        self.open = None;
        self.focus = None;
        self.matches.clear();
        (self.key, self.pending, self.ask, self.aim) = (None, None, None, false);
    }

    pub fn query(&self) -> Query {
        Query { text: self.query.text().to_string(), case: self.case, word: self.word, regex: self.regex }
    }

    /// The field with the keys.
    pub fn field(&mut self) -> Option<&mut Field> {
        match self.focus? {
            Focus::Query => Some(&mut self.query),
            Focus::With => Some(&mut self.with),
        }
    }

    /// The matches in document `id` as `buf` is now (found again if
    /// anything changed, here and now). Only while finding.
    pub fn matches(&mut self, id: u64, buf: &Buffer) -> &[Range<usize>] {
        if self.open != Some(Mode::Find) {
            return &[];
        }
        let key = (id, buf.revision(), self.query());
        if self.key.as_ref() != Some(&key) {
            self.matches = self.compiled(&key).map_or_else(Vec::new, |s| s.find_all(buf.rope(), LIMIT));
            self.key = Some(key);
        }
        &self.matches
    }

    /// The matches to draw: as [`Self::matches`] in a small text; in a big
    /// one those found last, while a search for the text as it is now
    /// goes to the worker ([`Self::ask`]).
    pub fn shown(&mut self, id: u64, buf: &Buffer) -> &[Range<usize>] {
        if self.open != Some(Mode::Find) || buf.len() <= NOW {
            return self.matches(id, buf);
        }
        let key = (id, buf.revision(), self.query());
        if self.key.as_ref() != Some(&key) && self.pending.as_ref() != Some(&key) {
            // Matches of another document or query are not shown meanwhile;
            // those of an earlier revision are, until the worker answers
            // (drawn clamped to the rows, so ranges past an edit are safe;
            // ⌘G, Enter and replace find them again first).
            if self.key.as_ref().is_none_or(|k| k.0 != id || k.2 != key.2) {
                self.matches.clear();
            }
            match self.compiled(&key) {
                Some(search) => {
                    self.pending = Some(key.clone());
                    self.ask = Some(Job { key, search, text: buf.snapshot() });
                }
                None => {
                    self.matches.clear();
                    self.key = Some(key);
                }
            }
        }
        &self.matches
    }

    /// The worker found matches; true when they are for the text and query
    /// as they are and typing asked for the first to be selected.
    pub fn found_by_worker(&mut self, done: Done) -> bool {
        if self.pending.as_ref() != Some(&done.key) {
            return false;
        }
        self.pending = None;
        self.matches = done.matches;
        self.key = Some(done.key);
        std::mem::take(&mut self.aim)
    }

    /// The query compiled for `key`; None when it finds nothing (empty,
    /// or a regex with an error, which the bar then says). The matches
    /// stay: the caller says when they go.
    fn compiled(&mut self, key: &Key) -> Option<Search> {
        match key.2.compile() {
            Ok(s) => {
                self.search = s.clone();
                self.error = None;
                s
            }
            Err(e) => {
                self.search = None;
                self.error = Some(e);
                None
            }
        }
    }

    /// The matches found last ([`Self::matches`] finds them again).
    pub fn found(&self) -> &[Range<usize>] {
        if self.open == Some(Mode::Find) { &self.matches } else { &[] }
    }

    /// What the bar says: «3 из 12», «Нет совпадений», a regex's error.
    pub fn status(&self, at: Option<usize>) -> String {
        if let Some(e) = &self.error {
            return e.clone();
        }
        match (self.matches.len(), at) {
            (0, _) if self.query.is_empty() => String::new(),
            (0, _) if self.pending.is_some() => "Ищу…".into(),
            (0, _) => "Нет совпадений".into(),
            (n, Some(i)) => format!("{} из {n}{}", i + 1, if n >= LIMIT { "+" } else { "" }),
            (n, None) => format!("{n}{}", if n >= LIMIT { "+" } else { "" }),
        }
    }

    /// The match the selection is on, if it is one.
    pub fn current(&self, buf: &Buffer) -> Option<usize> {
        let sel = buf.selection()?;
        self.matches.binary_search_by(|m| m.start.cmp(&sel.start)).ok().filter(|&i| self.matches[i] == sel)
    }

    /// Select the next match after the selection (`back`: before it),
    /// round the end. False when there is none.
    pub fn step(&mut self, id: u64, buf: &mut Buffer, back: bool) -> bool {
        let from = buf.selection().map_or(buf.caret(), |s| if back { s.start } else { s.end });
        let m = self.matches(id, buf);
        let found = if back { m.iter().rev().find(|r| r.end <= from).or(m.last()) } else { m.iter().find(|r| r.start >= from).or(m.first()) };
        let Some(r) = found.cloned() else { return false };
        buf.select(r);
        true
    }

    /// The query changed: select the first match from where the search
    /// began. In a big text, once the worker has found them.
    pub fn retarget(&mut self, id: u64, buf: &mut Buffer) {
        if buf.len() > NOW && self.key.as_ref().is_none_or(|k| *k != (id, buf.revision(), self.query())) {
            self.aim = true;
            self.shown(id, buf);
            return;
        }
        let origin = self.origin;
        let m = self.matches(id, buf);
        if let Some(r) = m.iter().find(|r| r.start >= origin).or(m.first()).cloned() {
            buf.select(r);
        }
    }

    /// Replace the selected match and go to the next one.
    pub fn replace_one(&mut self, id: u64, buf: &mut Buffer) {
        self.matches(id, buf);
        if let (Some(i), Some(s)) = (self.current(buf), &self.search) {
            let selected = std::slice::from_ref(&self.matches[i]);
            if let Some((range, replacement)) = s.replacements(buf, selected, self.with.text()).pop() {
                buf.edit(range, &replacement);
                self.origin = buf.caret();
            }
        }
        self.step(id, buf, false);
    }

    /// Replace every match, as one step of undo; how many there were.
    pub fn replace_all(&mut self, id: u64, buf: &mut Buffer) -> usize {
        if self.matches(id, buf).is_empty() {
            return 0;
        }
        let Some(s) = &self.search else { return 0 };
        let changes = s.replacements(buf, &self.matches, self.with.text());
        let count = changes.len();
        let at = buf.caret().min(buf.len());
        buf.edit_many(changes, at..at);
        count
    }

    /// The line (and column) a ⌘L query names, from 1.
    pub fn line(&self) -> Option<(u32, Option<u32>)> {
        let t = self.query.text().trim();
        let (l, c) = t.split_once([':', ',']).map_or((t, None), |(l, c)| (l, Some(c)));
        Some((l.trim().parse().ok().filter(|&n| n > 0)?, c.and_then(|c| c.trim().parse().ok())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(f: &mut Find, s: &str) {
        f.query = Field::new(s);
    }

    #[test]
    fn finding_steps_round_and_counts() {
        let mut b = Buffer::new("one two one\nthree one");
        let mut f = Find::default();
        f.show(false, None, 0);
        typed(&mut f, "one");
        f.retarget(1, &mut b);
        assert_eq!(b.selection(), Some(0..3));
        assert_eq!(f.status(f.current(&b)), "1 из 3");
        assert!(f.step(1, &mut b, false));
        assert_eq!(b.selection(), Some(8..11));
        f.step(1, &mut b, false);
        f.step(1, &mut b, false);
        assert_eq!(b.selection(), Some(0..3), "round the end");
        f.step(1, &mut b, true);
        assert_eq!(b.selection(), Some(18..21), "and back round the start");
        typed(&mut f, "zzz");
        assert_eq!((f.matches(1, &b).len(), f.status(None)), (0, "Нет совпадений".to_string()));
        f.regex = true;
        typed(&mut f, "(");
        f.matches(1, &b);
        assert!(!f.status(None).is_empty() && f.status(None) != "Нет совпадений", "the regex's error");
    }

    #[test]
    fn replacing_one_and_all() {
        let mut b = Buffer::new("a1 a2 a3");
        let mut f = Find::default();
        f.show(true, Some("a".into()), 0);
        assert_eq!(f.focus, Some(Focus::With), "a query from the selection: replace has the keys");
        f.with = Field::new("b");
        f.retarget(1, &mut b);
        f.replace_one(1, &mut b);
        assert_eq!((b.text(), b.selection()), ("b1 a2 a3".to_string(), Some(3..4)));
        assert_eq!(f.replace_all(1, &mut b), 2);
        assert_eq!(b.text(), "b1 b2 b3");
        b.undo();
        assert_eq!(b.text(), "b1 a2 a3", "all at once is one step");
        f.regex = true;
        typed(&mut f, r"(\w)(\d)");
        f.with = Field::new("$2$1");
        f.replace_all(1, &mut b);
        assert_eq!(b.text(), "1b 2a 3a");
    }

    #[test]
    fn replace_one_expands_groups_in_context() {
        let mut f = Find { regex: true, ..Find::default() };
        f.show(true, Some(r"\B(o)".into()), 0);
        f.with = Field::new("<$1>");
        let mut b = Buffer::new("foo");
        f.retarget(1, &mut b);
        assert_eq!(b.selection(), Some(1..2));

        f.replace_one(1, &mut b);
        assert_eq!(b.text(), "f<o>o");
        assert!(b.undo());
        assert_eq!(b.text(), "foo");
    }

    #[test]
    fn replace_all_expands_groups_in_context() {
        let mut f = Find { case: true, regex: true, ..Find::default() };
        f.show(true, None, 0);
        typed(&mut f, r"\B([A-Z])");
        f.with = Field::new("_$1");

        let mut b = Buffer::new("fooBar");
        assert_eq!(f.replace_all(1, &mut b), 1);
        assert_eq!(b.text(), "foo_Bar");

        let original = "éAB\nA fooBar";
        let mut b = Buffer::new(original);
        assert_eq!(f.replace_all(2, &mut b), 3);
        assert_eq!(b.text(), "é_A_B\nA foo_Bar");
        assert!(b.undo());
        assert_eq!(b.text(), original);
        assert!(b.redo());
        assert_eq!(b.text(), "é_A_B\nA foo_Bar");

        f.regex = false;
        typed(&mut f, "Bar");
        assert_eq!(f.replace_all(2, &mut b), 1);
        assert_eq!(b.text(), "é_A_B\nA foo__$1");
    }

    #[test]
    fn a_big_text_is_searched_on_the_worker_and_the_first_match_selected_then() {
        let text = format!("{}needle {}", "x".repeat(NOW), "needle".repeat(2));
        let mut b = Buffer::new(&text);
        let mut f = Find::default();
        f.show(false, None, 0);
        typed(&mut f, "needle");
        f.retarget(1, &mut b);
        assert_eq!((b.selection(), f.shown(1, &b).len()), (None, 0), "nothing found on the window's thread");
        let job = f.ask.take().expect("a search for the worker");
        assert!(f.shown(1, &b).is_empty() && f.ask.is_none(), "asked once");
        assert!(f.found_by_worker(run(job)), "typing waited for it");
        f.retarget(1, &mut b);
        assert_eq!((b.selection(), f.status(f.current(&b))), (Some(NOW..NOW + 6), "1 из 3".to_string()));
        // An answer for an older text is not taken.
        b.place(0, false);
        b.type_text("y");
        f.shown(1, &b);
        let stale = Done { key: (1, 0, f.query()), matches: std::iter::once(0..1).collect() };
        assert!(!f.found_by_worker(stale));
        let fresh = run(f.ask.take().unwrap());
        f.found_by_worker(fresh);
        assert_eq!(f.shown(1, &b)[0], NOW + 1..NOW + 7);
    }

    /// The module's promise: in a big text the frame shows the matches
    /// found last while the worker finds them again after an edit; those
    /// of another query or document go at once. Matches of an earlier
    /// revision may run past the text: only drawing and the count use them,
    /// and the keys that move or replace find them again first.
    #[test]
    fn a_big_text_keeps_its_matches_while_the_worker_searches_again() {
        let text = format!("{}needle needle", "x".repeat(NOW));
        let mut b = Buffer::new(&text);
        let mut f = Find::default();
        f.show(false, None, 0);
        typed(&mut f, "needle");
        f.retarget(1, &mut b);
        let job = f.ask.take().unwrap();
        f.found_by_worker(run(job));
        assert_eq!(f.shown(1, &b), [NOW..NOW + 6, NOW + 7..NOW + 13]);
        // An edit far from them: the same document and query.
        b.place(0, false);
        b.type_text("y");
        assert_eq!(f.shown(1, &b).len(), 2, "the matches found last still show");
        assert!(f.ask.take().is_some(), "the worker is asked again");
        assert_eq!(f.status(None), "2");
        // The last match cut away: the old ranges now reach past the text.
        let len = b.len();
        b.edit(len - 7..len, "");
        assert!(f.found().iter().any(|m| m.end > b.len()), "stale ranges past the end");
        assert_eq!((f.shown(1, &b).len(), f.current(&b)), (2, None));
        assert!(f.step(1, &mut b, false), "⌘G finds them again first");
        assert_eq!((b.selection(), f.found().len()), (Some(NOW + 1..NOW + 7), 1));
        // Another query, another document: not shown meanwhile.
        b.place(0, false);
        b.type_text("z");
        typed(&mut f, "needl");
        assert!(f.shown(1, &b).is_empty());
        let job = f.ask.take().unwrap();
        f.found_by_worker(run(job));
        assert_eq!(f.shown(1, &b).len(), 1);
        assert!(f.shown(2, &b).is_empty(), "another document's");
    }

    #[test]
    fn a_line_and_maybe_a_column() {
        let mut f = Find::default();
        f.go_to();
        typed(&mut f, "42");
        assert_eq!(f.line(), Some((42, None)));
        typed(&mut f, " 7:3 ");
        assert_eq!(f.line(), Some((7, Some(3))));
        typed(&mut f, "x");
        assert_eq!(f.line(), None);
    }

    /// Review-2 (w18): «Заменить все» `(\w+)` → `$1_old` wipes every word
    /// instead of renaming it: `$1_old` reads as a group named «1_old».
    #[test]
    fn review2_replace_all_with_a_group_before_letters_keeps_the_words() {
        let mut f = Find { case: true, regex: true, ..Find::default() };
        f.show(true, None, 0);
        typed(&mut f, r"(\w+)");
        f.with = Field::new("$1_old");
        let mut b = Buffer::new("let count = total;");
        assert_eq!(f.replace_all(1, &mut b), 3);
        assert_eq!(b.text(), "let_old count_old = total_old;");
    }
}
