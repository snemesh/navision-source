// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One open document: its file, its text in a `nova_text::Buffer` (rope,
//! caret, selection, undo by edits), the state of the text last saved —
//! changed is any other state, so undoing back to it is clean again —
//! and how far it is on its way from and to the disk. No drawing, no
//! I/O: the window reads and writes files through `disk` and hands the
//! results here.

pub mod text;

use crate::disk::{Expect, Got, Stamp};
use nova_syntax::Lang;
use nova_text::{Buffer, Rope};
use std::path::{Path, PathBuf};
use text::{Eol, Indent};

/// How much of the text tells its indent.
const INDENT_SAMPLE: usize = 64 << 10;
/// Letters of the first line that may name the language.
const FIRST_LINE: usize = 256;

/// Where a document is on its way from the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Loading,
    Ready,
    /// It could not be read: why.
    Failed(String),
}

#[derive(Debug)]
pub struct Doc {
    pub id: u64,
    /// None: a new document that was never saved.
    pub path: Option<PathBuf>,
    pub buf: Buffer,
    pub state: State,
    pub eol: Eol,
    /// The file began with a byte order mark.
    pub bom: bool,
    pub lang: Option<Lang>,
    pub indent: Indent,
    /// Why it may not be saved over, if so (text that is not UTF-8).
    pub read_only: Option<String>,
    /// The file did not exist: it is made on the first save.
    pub new_file: bool,
    /// The state of the text being saved, while a save is under way.
    pub saving: Option<u64>,
    /// The line to show once it is read (from 1).
    pub line: Option<u32>,
    /// The number of an untitled document («Без названия 2»).
    pub untitled: u32,
    /// The version of the file the text was read from or saved as; None
    /// for a file not on the disk.
    pub stamp: Option<Stamp>,
    /// The file on the disk changed while the text had changes of its
    /// own, so it was not read again: a save asks first.
    pub outside: bool,
    /// The state of the text last read or saved.
    saved: u64,
}

/// A state no text is in: a document whose file is gone is changed.
const NOWHERE: u64 = u64::MAX;

impl Doc {
    /// A file being read.
    pub fn loading(id: u64, path: PathBuf, line: Option<u32>) -> Self {
        let mut d = Self::untitled(id, 0);
        d.lang = Lang::of_file(&path, "");
        d.path = Some(path);
        d.state = State::Loading;
        d.line = line;
        d
    }

    /// A new empty document, «Без названия» (`n` > 1: with its number).
    pub fn untitled(id: u64, n: u32) -> Self {
        let buf = Buffer::new("");
        let saved = buf.state();
        Self { id, path: None, buf, state: State::Ready, eol: Eol::Lf, lang: None, indent: Indent::Spaces(4), read_only: None, new_file: false, saving: None, line: None, untitled: n, stamp: None, outside: false, saved, bom: false }
    }

    /// A text an editor that is gone never saved (`crate::recover`), of
    /// the file `path` if it had one: changed, whatever is on the disk, and
    /// a save over that file asks first — what is there is not what this
    /// text was typed over. A save writes it in `form`, as the file was.
    pub fn recovered(id: u64, n: u32, path: Option<PathBuf>, text: &str, form: crate::recover::Form) -> Self {
        let mut d = Self::untitled(id, n);
        let first: String = text.lines().next().unwrap_or_default().chars().take(FIRST_LINE).collect();
        d.lang = path.as_deref().and_then(|p| Lang::of_file(p, &first));
        d.indent = text::indent_of(&text[..text.floor_char_boundary(INDENT_SAMPLE)], d.lang);
        d.buf.reset(Rope::from_str(text));
        (d.path, d.new_file, d.saved) = (path, true, NOWHERE);
        (d.eol, d.bom) = (form.eol, form.bom);
        d
    }

    /// The file was read (None: it does not exist yet). The caret goes to
    /// [`Self::line`] if one was asked for, else to the start.
    pub fn loaded(&mut self, got: Option<Got>) {
        self.new_file = got.is_none();
        self.take(got);
        if let Some(n) = self.line.take() {
            let at = self.buf.line_start((n as usize).saturating_sub(1).min(self.buf.lines().saturating_sub(1)));
            self.buf.place(at, false);
        }
    }

    /// The file was read again after it changed on the disk: its text in
    /// place of this one, the caret on the same line and column as near
    /// as the new text has them. Undo goes back no further than this.
    pub fn reloaded(&mut self, got: Option<Got>) {
        let Some(got) = got else { return self.gone() };
        let line = self.buf.line_of(self.buf.caret());
        let col = self.buf.caret() - self.buf.line_start(line);
        self.new_file = false;
        self.take(Some(got));
        let line = line.min(self.buf.lines().saturating_sub(1));
        let r = self.buf.line_range(line);
        self.buf.place((r.start + col).min(r.end), false);
    }

    fn take(&mut self, got: Option<Got>) {
        let (decoded, stamp) = match got {
            Some((d, s)) => (d, Some(s)),
            None => (text::Decoded { text: Rope::new(), eol: Eol::Lf, lossy: false, bom: false }, None),
        };
        let text::Decoded { text, eol, lossy, bom } = decoded;
        // The first line names the language (`#!/bin/sh`); its start is enough.
        let first: String = text.line(0).chars().take(FIRST_LINE).collect();
        self.lang = self.path.as_deref().and_then(|p| Lang::of_file(p, &first));
        let cut = text.char_to_byte(text.byte_to_char(text.len_bytes().min(INDENT_SAMPLE)));
        self.indent = text::indent_of(&text.byte_slice(..cut).to_string(), self.lang);
        (self.eol, self.bom, self.stamp, self.outside) = (eol, bom, stamp, false);
        self.read_only = lossy.then(|| "Файл не в UTF-8: только чтение".to_string());
        self.buf.reset(text);
        self.saved = self.buf.state();
        self.state = State::Ready;
    }

    /// The file was deleted or moved away on the disk: the text stays and
    /// counts as changed, so closing asks, and a save makes the file again.
    pub fn gone(&mut self) {
        (self.stamp, self.new_file, self.outside) = (None, true, false);
        self.saved = NOWHERE;
    }

    /// The file on the disk is another version than `now` (None: no file).
    pub fn differs(&self, now: Option<Stamp>) -> bool {
        self.state == State::Ready && now != self.stamp && !(now.is_none() && self.new_file)
    }

    /// What a save expects to find on the disk.
    pub fn expect(&self) -> Expect {
        match self.stamp {
            Some(s) => Expect::Same(s),
            None if self.new_file => Expect::Absent,
            None => Expect::Any,
        }
    }

    /// The file read as `bytes`, for tests of what shows it.
    #[cfg(test)]
    pub fn loaded_bytes(&mut self, bytes: &[u8]) {
        let stamp = Stamp::read(&std::env::temp_dir()).unwrap().unwrap();
        self.loaded(Some((text::decode(bytes).unwrap(), stamp)));
    }

    pub fn failed(&mut self, why: String) {
        self.state = State::Failed(why);
    }

    /// Put the caret at the start of line `n` (from 1); the next frame
    /// scrolls to it. Before the file is read, it waits for it.
    pub fn go_to_line(&mut self, n: u32) {
        if self.state == State::Loading {
            self.line = Some(n);
            return;
        }
        let last = self.buf.lines().saturating_sub(1);
        let at = self.buf.line_start((n as usize).saturating_sub(1).min(last));
        self.buf.place(at, false);
    }

    /// The text differs from what was last read or saved.
    pub fn dirty(&self) -> bool {
        self.state == State::Ready && self.buf.state() != self.saved
    }

    /// A new document nobody typed in: the next file opened takes its place.
    pub fn blank(&self) -> bool {
        self.path.is_none() && self.buf.is_empty() && self.saving.is_none()
    }

    /// The name on its tab.
    pub fn name(&self) -> String {
        match (&self.path, self.untitled) {
            (Some(p), _) => p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned()),
            (None, n) if n > 1 => format!("Без названия {n}"),
            (None, _) => "Без названия".into(),
        }
    }

    /// The folder it is in, by its name, for the title.
    pub fn folder(&self) -> Option<String> {
        let parent = self.path.as_deref()?.parent()?;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if home.as_deref() == Some(parent) {
            return Some("~".into());
        }
        parent.file_name().map(|n| n.to_string_lossy().into_owned())
    }

    /// A save begins: the text to write (a snapshot, nothing copied) and
    /// the state it is of. Typing on starts a new state.
    pub fn begin_save(&mut self) -> (Rope, u64) {
        self.buf.seal();
        let state = self.buf.state();
        self.saving = Some(state);
        (self.buf.snapshot(), state)
    }

    /// A save of `state` to `path` went through; the file is now `stamp`,
    /// the text in UTF-8, so it may be saved over from now on.
    pub fn saved(&mut self, path: PathBuf, state: u64, stamp: Stamp) {
        (self.stamp, self.outside, self.read_only) = (Some(stamp), false, None);
        if self.saving == Some(state) {
            self.saving = None;
        }
        if self.path.as_deref() != Some(path.as_path()) {
            let first = self.buf.line(0).into_owned();
            self.lang = Lang::of_file(&path, &first);
            self.path = Some(path);
        }
        self.saved = state;
        self.new_file = false;
    }

    /// The file read with letters lost, which no save may write over.
    pub fn lossy(&self) -> Option<Stamp> {
        self.stamp.filter(|_| self.read_only.is_some())
    }

    /// The path a save goes to, if it has one and may be saved over.
    pub fn save_path(&self) -> Option<&Path> {
        self.path.as_deref().filter(|_| self.read_only.is_none())
    }

    /// The line (from 1) and column (from 1, in characters) of `at`.
    pub fn line_col(&self, at: usize) -> (usize, usize) {
        let at = nova_text::floor(self.buf.rope(), at);
        let line = self.buf.line_of(at);
        let start = self.buf.line_start(line);
        (line + 1, self.buf.rope().byte_slice(start..at).len_chars() + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(text: &str) -> Doc {
        let mut d = Doc::loading(1, "/p/main.rs".into(), None);
        d.loaded(Some(got(text)));
        d
    }

    fn got(text: &str) -> Got {
        let d = std::env::temp_dir();
        (text::decode(text.as_bytes()).unwrap(), Stamp::read(&d).unwrap().unwrap())
    }

    #[test]
    fn a_change_shows_until_saved_or_undone() {
        let mut d = loaded("fn main() {}\n");
        assert!(!d.dirty() && d.buf.caret() == 0, "read: clean, the caret at the start");
        d.buf.type_text("x");
        assert!(d.dirty());
        d.buf.undo();
        assert!(!d.dirty(), "undone back to the file");
        d.buf.type_text("// hi\n");
        let (rope, state) = d.begin_save();
        assert_eq!(rope.to_string(), "// hi\nfn main() {}\n");
        d.buf.type_text("more");
        d.saved("/p/main.rs".into(), state, got("").1);
        assert!(d.dirty(), "typed while it was being saved");
        d.buf.undo();
        assert!(!d.dirty() && d.saving.is_none(), "back to what was saved");
        assert_eq!(d.lang, Some(Lang::Rust));
    }

    #[test]
    fn a_file_opens_at_the_line_asked_for() {
        let mut d = Doc::loading(1, "/p/a.txt".into(), Some(3));
        d.loaded(Some(got("one\ntwo\nthree\nfour")));
        assert_eq!(d.buf.caret(), 8);
        d.go_to_line(99);
        assert_eq!(d.buf.caret(), 14, "past the end: the last line");
        assert_eq!(d.line_col(d.buf.len()), (4, 5));
        let d = loaded("ab\nцде");
        assert_eq!((d.line_col(7), d.line_col(6)), ((2, 3), (2, 2)), "inside a letter: before it");
    }

    #[test]
    fn names_and_what_may_be_saved() {
        assert_eq!(Doc::untitled(1, 1).name(), "Без названия");
        assert_eq!(Doc::untitled(2, 3).name(), "Без названия 3");
        assert!(Doc::untitled(1, 1).blank() && !Doc::untitled(1, 1).dirty());
        let mut new = Doc::loading(3, "/p/new.md".into(), None);
        assert!(!new.dirty(), "nothing to lose while it is read");
        new.loaded(None);
        assert!(new.new_file && new.name() == "new.md" && new.folder().as_deref() == Some("p"));
        assert_eq!(new.lang, Some(Lang::Markdown));
        let mut lossy = Doc::loading(4, "/p/latin1.txt".into(), None);
        lossy.loaded(Some((text::decode(b"caf\xe9").unwrap(), got("").1)));
        assert!(lossy.read_only.is_some() && lossy.save_path().is_none() && lossy.lossy().is_some());
        lossy.saved("/p/utf8.txt".into(), lossy.buf.state(), got("").1);
        assert!(lossy.read_only.is_none() && lossy.lossy().is_none() && lossy.save_path().is_some(), "saved as UTF-8 elsewhere");
    }

    #[test]
    fn a_file_changed_on_the_disk_is_read_again_where_the_caret_was() {
        let mut d = loaded("one\ntwo three\n");
        let read = d.stamp;
        assert_eq!(d.expect(), Expect::Same(read.unwrap()));
        assert!(!d.differs(read) && d.differs(None));
        d.buf.place(8, false);
        d.reloaded(Some(got("zero\none\ntwo\n")));
        assert_eq!((d.buf.text().as_str(), d.line_col(d.buf.caret()), d.dirty()), ("zero\none\ntwo\n", (2, 4), false), "line 2, the column as near as it goes");
        assert!(!d.buf.undo(), "undo goes no further back than the file read again");
        d.reloaded(None);
        assert!(d.dirty() && d.new_file && d.expect() == Expect::Absent, "deleted: the text stays, changed");
        assert!(!d.differs(None), "and stays gone");
    }
}
