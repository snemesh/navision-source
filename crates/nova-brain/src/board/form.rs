// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the user types on the board page: the panel of one work (its
//! title, what it is for, when it is done, what it changes, what it comes
//! after, and why it is taken off the plan), the note being written, and
//! how their fields take keys — as the project page's fields do.

use crate::words::board as w;
use crate::{Draft, Effect, Key, Layout, Mods};
use nova_agent::board::{Item, Kind, Plan};
use nova_edit::{Clip, Lines};

/// A text field of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// The project's goal.
    Goal,
    Title,
    /// What a work is for.
    Why,
    /// When it is done.
    Done,
    /// What it changes, the paths by commas.
    Owns,
    /// Why it is taken off the plan.
    DropWhy,
    /// The note being written: lines.
    Note,
    /// Why a note is taken off.
    Removal,
}

impl Field {
    /// One line: Enter is the page's (to save), a paste is joined.
    pub fn one_line(self) -> bool {
        self != Field::Note
    }

    /// A field of the work's panel.
    pub fn in_panel(self) -> bool {
        matches!(self, Field::Title | Field::Why | Field::Done | Field::Owns | Field::DropWhy)
    }
}

/// One work looked at and changed, or a new one.
#[derive(Debug, Clone, Default)]
pub struct Panel {
    /// The work's id; `None`: a new one.
    pub work: Option<String>,
    pub title: Draft,
    pub why: Draft,
    pub done: Draft,
    pub owns: Draft,
    pub after: Vec<String>,
    /// «Убрать из плана…» was pressed: why.
    pub dropping: Option<Draft>,
    /// The work is done by a session: its goal is that session's now.
    pub started: bool,
    /// The work has ended: it is only looked at.
    pub ended: bool,
}

/// The paths a field holds, by commas or lines.
pub fn paths(text: &str) -> Vec<String> {
    text.split([',', '\n']).map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect()
}

impl Panel {
    /// The panel of `item` as the board holds it.
    pub fn of(item: &Item) -> Panel {
        Panel {
            work: Some(item.id.clone()),
            title: Draft::new(&item.title),
            why: Draft::new(&item.goal),
            done: Draft::new(&item.done_when),
            owns: Draft::new(&item.owns.join(", ")),
            after: item.after.clone(),
            dropping: None,
            // Archived with its goal open, its goal is the board's again.
            started: item.session.is_some() && item.end.is_none(),
            // An unsettled work (archived with its goal open) may still be dropped.
            ended: item.over(),
        }
    }

    pub fn draft(&self, f: Field) -> Option<&Draft> {
        if self.ended {
            return None;
        }
        match f {
            Field::Title => Some(&self.title),
            Field::Why if !self.started => Some(&self.why),
            Field::Done if !self.started => Some(&self.done),
            Field::Owns => Some(&self.owns),
            Field::DropWhy => self.dropping.as_ref(),
            _ => None,
        }
    }

    pub fn draft_mut(&mut self, f: Field) -> Option<&mut Draft> {
        if self.ended {
            return None;
        }
        match f {
            Field::Title => Some(&mut self.title),
            Field::Why if !self.started => Some(&mut self.why),
            Field::Done if !self.started => Some(&mut self.done),
            Field::Owns => Some(&mut self.owns),
            Field::DropWhy => self.dropping.as_mut(),
            _ => None,
        }
    }

    /// Its fields, in Tab order.
    pub fn fields(&self) -> Vec<Field> {
        [Field::Title, Field::Why, Field::Done, Field::Owns, Field::DropWhy].into_iter().filter(|&f| self.draft(f).is_some()).collect()
    }

    pub fn toggle_after(&mut self, id: &str) {
        match self.after.iter().position(|a| a == id) {
            Some(at) => drop(self.after.remove(at)),
            None => self.after.push(id.to_string()),
        }
    }

    /// What to write of the work: what changed from `was` (none: a new
    /// work, which needs its title). `Ok(None)`: nothing changed.
    pub fn plan(&self, was: Option<&Item>) -> Result<Option<Plan>, String> {
        let text = |d: &Draft| d.text().trim().to_string();
        let (title, why, done, owns) = (text(&self.title), text(&self.why), text(&self.done), paths(self.owns.text()));
        let Some(was) = was else {
            if title.is_empty() {
                return Err(w::name_the_work().into());
            }
            let some = |t: String| Some(t).filter(|t| !t.is_empty());
            let plan = Plan { id: None, title: Some(title), goal: some(why), done_when: some(done), owns: Some(owns), after: Some(self.after.clone()) };
            return Ok(Some(plan));
        };
        // Words emptied stay as they were: the board never writes a blank title or goal.
        let changed = |now: String, then: &str| Some(now).filter(|n| !n.is_empty() && n != then);
        let plan = Plan {
            id: Some(was.id.clone()),
            title: changed(title, &was.title),
            goal: changed(why, &was.goal).filter(|_| !self.started),
            done_when: changed(done, &was.done_when).filter(|_| !self.started),
            owns: Some(owns).filter(|o| *o != was.owns),
            after: Some(self.after.clone()).filter(|a| *a != was.after),
        };
        let nothing = plan.title.is_none() && plan.goal.is_none() && plan.done_when.is_none() && plan.owns.is_none() && plan.after.is_none();
        Ok((!nothing).then_some(plan))
    }
}

/// The note being written.
#[derive(Debug, Clone, Default)]
pub struct NoteForm {
    pub text: Draft,
    pub kind: Kind,
    /// The works it is for; none: for all.
    pub for_items: Vec<String>,
}

impl NoteForm {
    /// A work in or out of «для»; `None`: for all again.
    pub fn toggle_for(&mut self, work: Option<&str>) {
        match work {
            None => self.for_items.clear(),
            Some(id) => match self.for_items.iter().position(|f| f == id) {
                Some(at) => drop(self.for_items.remove(at)),
                None => self.for_items.push(id.to_string()),
            },
        }
    }

    /// It was written: the next one starts empty, of the same kind.
    pub fn written(&mut self) {
        self.text = Draft::default();
        self.for_items.clear();
    }
}

/// A key for `draft`, which is `field`; `layout`: its lines as drawn (a
/// one-line field's are its text). False when it is the page's: Esc,
/// Enter in a one-line field, ⌘Enter anywhere.
pub(super) fn key(draft: &mut Draft, field: Field, key: Key, mods: Mods, layout: &dyn Layout) -> (bool, Option<Effect>) {
    match key {
        Key::Escape => (false, None),
        Key::Enter if mods.cmd || field.one_line() => (false, None),
        Key::Enter => {
            draft.type_text("\n");
            (true, None)
        }
        Key::Char(c) if !mods.cmd => {
            draft.type_text(c.encode_utf8(&mut [0; 4]));
            (true, None)
        }
        _ => {
            let Some(command) = nova_edit::command(key, mods) else { return (true, None) };
            let plain;
            let lines: &dyn Layout = if field.one_line() {
                plain = Lines::plain(draft.text());
                &plain
            } else {
                layout
            };
            let effect = draft.apply(&command, lines).map(|clip| match clip {
                Clip::Copy(text) => Effect::Copy(text),
                Clip::Paste => Effect::Paste,
            });
            (true, effect)
        }
    }
}

/// Pasted text into `draft`; a one-line field takes it on one line.
pub(super) fn paste(draft: &mut Draft, field: Field, text: &str) {
    if field.one_line() {
        let line: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        draft.paste(&line.join(" "));
    } else {
        draft.paste(text);
    }
}
