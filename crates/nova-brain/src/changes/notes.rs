// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Comments on the lines of «Изменения», as Claude Code's diff review: a
//! person points at a line and says what to change there; the comments
//! gather on their lines, and «Отправить агенту» sends them all as one
//! message, each with its file, line and the line itself, for the agent to
//! answer with a new diff. One comment is written at a time, in its own
//! field under its line, which has the window's keys while it is open.

use crate::{BrainApp, Draft, Effect, Key, Lines, Mods};
use nova_edit::Clip;

/// A comment on a line.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub path: String,
    /// The line's number in the file (the new side's; a removed line's old).
    pub line: u32,
    /// The line as the diff shows it, with its `+`/`-`; empty when not known
    /// (a finding of the agent's review on a file not opened).
    pub quote: String,
    pub text: String,
    /// A finding of the agent's review ([`super::review`]); the person's own: none.
    pub found: Option<super::review::Severity>,
}

impl Note {
    /// It is on a removed line: its number is the old side's. A line's
    /// number may be on both sides of a diff (a line removed and one added
    /// where it was); the side tells them apart. A finding is on the new side.
    pub fn old(&self) -> bool {
        self.quote.starts_with('-')
    }
}

/// The comment being written: under the line it is about.
pub struct Editing {
    pub path: String,
    pub line: u32,
    pub quote: String,
    pub draft: Draft,
    /// It has the window's keys: a press elsewhere gives them back.
    pub typing: bool,
}

impl Editing {
    /// On a removed line, as [`Note::old`].
    pub fn old(&self) -> bool {
        self.quote.starts_with('-')
    }
}

#[derive(Default)]
pub struct Notes {
    pub list: Vec<Note>,
    pub editing: Option<Editing>,
    /// The session they are of: another chat shown starts with none.
    of: Option<u64>,
    /// What the pane said of the last review: it goes with the findings.
    pub said: Option<String>,
}

impl Notes {
    /// Drop them all («Сбросить»).
    pub fn clear(&mut self) {
        let of = self.of;
        *self = Notes { of, ..Notes::default() };
    }

    /// The comments are of `session` from now: another's are dropped.
    pub fn keep_for(&mut self, session: u64) {
        if self.of != Some(session) {
            self.list.clear();
            self.editing = None;
            self.said = None;
            self.of = Some(session);
        }
    }

    /// A review's findings: they replace the last review's, the person's
    /// own comments stay (on a line with one, the person's wins).
    pub fn found(&mut self, found: Vec<Note>) {
        self.list.retain(|n| n.found.is_none());
        for f in found {
            if self.on(&f.path, f.line, false).is_none() {
                self.list.push(f);
            }
        }
        self.list.sort_by(|a, b| (a.path.as_str(), a.line).cmp(&(b.path.as_str(), b.line)));
    }

    /// How many comments the file `path` has.
    pub fn count(&self, path: &str) -> usize {
        self.list.iter().filter(|n| n.path == path).count()
    }

    /// Start writing on `line` of `path`: its comment so far, if it has one.
    pub fn begin(&mut self, path: &str, line: u32, quote: &str) {
        let text = self.on(path, line, quote.starts_with('-')).map_or("", |(_, n)| n.text.as_str());
        let mut draft = Draft::new(text);
        draft.place(text.len(), false);
        self.editing = Some(Editing { path: path.into(), line, quote: quote.into(), draft, typing: true });
    }

    /// Keep the comment being written (an empty one removes it).
    pub fn save(&mut self) {
        let Some(e) = self.editing.take() else { return };
        let text = e.draft.text().trim().to_string();
        // A finding edited keeps its mark, unless its words are the person's now.
        let before = self.on(&e.path, e.line, e.old()).map(|(_, n)| (n.found, n.text.clone(), n.quote.clone()));
        self.list.retain(|n| !(n.path == e.path && n.line == e.line && n.old() == e.old()));
        if !text.is_empty() {
            let found = before.as_ref().and_then(|(f, t, _)| f.filter(|_| *t == text));
            let quote = if e.quote.is_empty() { before.map(|b| b.2).unwrap_or_default() } else { e.quote };
            self.list.push(Note { path: e.path, line: e.line, quote, text, found });
            self.list.sort_by(|a, b| (a.path.as_str(), a.line).cmp(&(b.path.as_str(), b.line)));
        }
    }

    pub fn cancel(&mut self) {
        self.editing = None;
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.list.len() {
            self.list.remove(i);
        }
    }

    /// The comment on `line` of `path` (on its removed side: `old`), and its index.
    pub fn on(&self, path: &str, line: u32, old: bool) -> Option<(usize, &Note)> {
        self.list.iter().enumerate().find(|(_, n)| n.path == path && n.line == line && n.old() == old)
    }

    /// A key while the comment's field has the keys.
    pub fn key(&mut self, key: Key, mods: Mods) -> Option<Effect> {
        let draft = &mut self.editing.as_mut()?.draft;
        match key {
            Key::Char(c) if !mods.cmd => {
                draft.type_text(c.encode_utf8(&mut [0; 4]));
                None
            }
            _ => {
                let command = nova_edit::command(key, mods)?;
                let lines = Lines::plain(draft.text());
                draft.apply(&command, &lines).map(|clip| match clip {
                    Clip::Copy(text) => Effect::Copy(text),
                    Clip::Paste => Effect::Paste,
                })
            }
        }
    }

    /// The message the comments make, for the agent.
    pub fn message(&self) -> String {
        let mut out = crate::words::forge::notes_ask().to_string();
        for n in &self.list {
            out.push_str(&format!("\n\n`{}:{}`", n.path, n.line));
            if !n.quote.trim().is_empty() {
                out.push_str(&format!(" `{}`", n.quote.trim_end()));
            }
            if let Some(f) = n.found {
                out.push_str(&format!(" ({})", f.word()));
            }
            out.push_str(&format!("\n{}", n.text));
        }
        out
    }
}

impl BrainApp {
    /// Send the comments to the shown chat's agent, as one message; they
    /// go once it is not at work.
    pub fn send_notes(&mut self) {
        let notes = &mut self.changes.notes;
        notes.save();
        if notes.list.is_empty() || self.working() {
            return;
        }
        let Some(id) = self.current else { return };
        let text = self.changes.notes.message();
        self.notes_cleared();
        self.scroll.stick = true;
        self.say_plain(id, text);
    }
}

impl BrainApp {
    /// The comments are gone (sent or dropped): so is what the pane said of the review.
    pub fn notes_cleared(&mut self) {
        let said = self.changes.notes.said.take();
        if said.is_some() && self.forge.note == said {
            self.forge.note = None;
        }
        self.changes.notes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_gather_by_line_and_make_one_message() {
        let mut n = Notes::default();
        n.begin("src/limits.rs", 42, "+    let window = 5;");
        n.editing.as_mut().unwrap().draft.type_text("Возьми окно из ответа CLI");
        n.save();
        n.begin("src/a.rs", 7, "-old");
        n.editing.as_mut().unwrap().draft.type_text("  ");
        n.save();
        assert_eq!(n.list.len(), 1, "an empty comment is not kept");
        n.begin("src/limits.rs", 42, "+    let window = 5;");
        assert_eq!(n.editing.as_ref().unwrap().draft.text(), "Возьми окно из ответа CLI", "its comment so far");
        n.cancel();
        let m = n.message();
        assert!(m.contains("`src/limits.rs:42` `+    let window = 5;`\nВозьми окно из ответа CLI"), "{m}");
    }

    #[test]
    fn a_number_on_both_sides_of_the_diff_has_a_comment_on_each() {
        let mut n = Notes::default();
        n.begin("a.rs", 31, "-    old();");
        n.editing.as_mut().unwrap().draft.type_text("was this needed?");
        n.save();
        n.found(vec![Note { path: "a.rs".into(), line: 31, quote: String::new(), text: "new() can fail".into(), found: Some(super::super::review::Severity::Bug) }]);
        assert_eq!(n.list.len(), 2, "the removed line's and the added line's");
        assert_eq!(n.on("a.rs", 31, true).map(|(_, x)| x.text.as_str()), Some("was this needed?"));
        assert_eq!(n.on("a.rs", 31, false).map(|(_, x)| x.text.as_str()), Some("new() can fail"));
        assert_eq!(n.count("a.rs"), 2);
    }
}
