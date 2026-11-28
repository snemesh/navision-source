// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's own navigation, as in macOS's System Settings: the
//! sections seen, back and forward through them, and the search field over
//! the sidebar with what it found and the setting a result lit up.
//! Nothing here is the compositor's: it is the window's alone.

use nova_edit::{Clip, Field, Lines};
use nova_ipc::SectionId;
use nova_shell_ui::{settings, FieldView};

#[derive(Debug)]
pub struct Nav {
    /// Sections seen, in order, and where the window is among them.
    seen: Vec<SectionId>,
    at: usize,
    search: Field,
    pub searching: bool,
    found: Vec<settings::SearchHit>,
    /// The title of the row a result led to.
    pub highlight: Option<&'static str>,
    /// The Помощник's own window: its sections only ([`settings::ASSISTANT_SIDEBAR`]).
    pub assistant: bool,
    /// The account card's name: the user's login (none in tests: «Аккаунты»).
    pub user: String,
}

/// What a key in the search field asks of the window.
#[derive(Debug, PartialEq, Eq)]
pub enum Typed {
    Nothing,
    Copy(String),
    Paste,
}

impl Nav {
    pub fn new(section: SectionId) -> Self {
        let (search, found) = (Field::default(), Vec::new());
        Nav { seen: vec![section], at: 0, search, searching: false, found, highlight: None, assistant: false, user: String::new() }
    }

    /// The Помощник's own window: the search finds its sections only.
    pub fn of_assistant(section: SectionId) -> Self {
        Nav { assistant: true, ..Nav::new(section) }
    }

    /// `section` is one of this window's ([`settings::window_of`]); Голос is in both.
    pub fn has(&self, section: SectionId) -> bool {
        let window = if self.assistant { settings::Window::Assistant } else { settings::Window::System };
        settings::window_of(section) == window || self.assistant && section == SectionId::Speech
    }

    pub fn section(&self) -> SectionId {
        self.seen[self.at]
    }

    /// `section` opens: what was ahead of the window is dropped, as a
    /// browser does; the same section again changes nothing.
    pub fn go(&mut self, section: SectionId) -> bool {
        if section == self.section() {
            return false;
        }
        self.seen.truncate(self.at + 1);
        self.seen.push(section);
        self.at += 1;
        true
    }

    pub fn back(&mut self) -> bool {
        let moved = self.at > 0;
        self.at = self.at.saturating_sub(1);
        moved
    }

    pub fn forward(&mut self) -> bool {
        let moved = self.at + 1 < self.seen.len();
        if moved {
            self.at += 1;
        }
        moved
    }

    /// A press in the search field at byte `at`.
    pub fn focus_search(&mut self, at: usize) {
        self.searching = true;
        self.search.place(at.min(self.search.text().len()), false);
    }

    /// A drag, Shift+press, double or triple press in the search field.
    pub fn search_gesture(&mut self, at: usize, gesture: nova_edit::Gesture) {
        self.searching = true;
        self.search.gesture(at, gesture);
    }

    /// What is selected in the search field, if anything.
    pub fn search_selection(&self) -> Option<std::ops::Range<usize>> {
        self.search.selection()
    }

    /// A line of the search field's own menu (cut, copy, paste…).
    pub fn search_edit(&mut self, command: nova_edit::Command) -> Typed {
        let out = match self.search.apply(&command, &Lines::plain(self.search.text())) {
            Some(Clip::Copy(t)) => Typed::Copy(t),
            Some(Clip::Paste) => Typed::Paste,
            None => Typed::Nothing,
        };
        self.refind(out)
    }

    /// A key while the search field has the keyboard: Escape clears the
    /// text, and with none leaves the field.
    pub fn key(&mut self, key: nova_edit::Key, mods: nova_edit::Mods, text: Option<&str>) -> Typed {
        if key == nova_edit::Key::Escape {
            if self.search.is_empty() {
                self.searching = false;
            } else {
                self.search = Field::default();
            }
            return self.refind(Typed::Nothing);
        }
        let out = match nova_edit::command(key, mods) {
            Some(cmd) => match self.search.apply(&cmd, &Lines::plain(self.search.text())) {
                Some(Clip::Copy(t)) => Typed::Copy(t),
                Some(Clip::Paste) => Typed::Paste,
                None => Typed::Nothing,
            },
            None => {
                if let Some(t) = text.filter(|t| !mods.cmd && !t.chars().any(char::is_control)) {
                    self.search.type_text(t);
                }
                Typed::Nothing
            }
        };
        self.refind(out)
    }

    /// Text pasted or dictated into the search field.
    pub fn paste(&mut self, text: &str) {
        self.search.paste(text.lines().next().unwrap_or(""));
        self.refind(Typed::Nothing);
    }

    fn refind(&mut self, out: Typed) -> Typed {
        let found = settings::search(self.search.text());
        // A section with no page of its own (the old «System Brain», whose key opens another) is not found.
        self.found = found.into_iter().filter(|h| self.has(h.section) && settings::shown_for(h.section) == h.section).collect();
        out
    }

    /// Result `i` of the search: its section opens, its setting is lit;
    /// with what brings it into sight when it is on a tab or a page inside
    /// the section ([`settings::Deep`]).
    pub fn pick(&mut self, i: usize) -> Option<(SectionId, Option<&'static nova_ipc::SettingsAction>)> {
        let hit = *self.found.get(i)?;
        self.highlight = (hit.label != nova_shell_ui::section_of(hit.section).name()).then_some(hit.label);
        self.go(hit.section);
        Some((hit.section, hit.go))
    }

    /// What the frame draws of it.
    pub fn view(&self) -> settings::SettingsNav<'_> {
        let (caret, anchor) = match self.search.selection() {
            Some(r) if self.search.caret() == r.start => (r.start, r.end),
            Some(r) => (r.end, r.start),
            None => (self.search.caret(), self.search.caret()),
        };
        settings::SettingsNav {
            search: FieldView { text: self.search.text(), caret, anchor, focused: self.searching, masked: false, placeholder: "" },
            results: &self.found,
            back: self.at > 0,
            forward: self.at + 1 < self.seen.len(),
            highlight: self.highlight,
            open: Some(self.section()),
            assistant: self.assistant,
            user: &self.user,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_edit::{Key, Mods};

    #[test]
    fn back_and_forward_go_through_the_sections_seen() {
        let mut n = Nav::new(SectionId::Wifi);
        assert!(n.go(SectionId::Keyboard) && n.go(SectionId::Shortcuts));
        assert!(!n.go(SectionId::Shortcuts), "the same section again");
        assert!(n.back() && n.back());
        assert_eq!(n.section(), SectionId::Wifi);
        assert!(!n.back(), "nothing before the first");
        assert!(n.forward());
        n.go(SectionId::Speech);
        assert!(!n.forward(), "what was ahead is dropped");
        assert_eq!((n.view().back, n.view().forward), (true, false));
    }

    #[test]
    fn typing_finds_and_a_result_opens_its_section_with_its_setting_lit() {
        let mut n = Nav::new(SectionId::Wifi);
        n.focus_search(0);
        for c in "прокрутк".chars() {
            n.key(Key::Char(c), Mods::default(), Some(&c.to_string()));
        }
        let i = n.view().results.iter().position(|h| h.label == "Естественная прокрутка").expect("found");
        assert_eq!(n.pick(i), Some((SectionId::Mouse, None)));
        assert_eq!((n.section(), n.highlight), (SectionId::Mouse, Some("Естественная прокрутка")));
        n.key(Key::Escape, Mods::default(), None);
        assert!(n.view().search.text.is_empty() && n.searching, "Escape clears");
        n.key(Key::Escape, Mods::default(), None);
        assert!(!n.searching, "and then leaves the field");
    }

    /// The Помощник's window does not lead its search to the page Settings no longer have (#2670): what the
    /// old «System Brain» page named is not among the results.
    #[test]
    fn the_search_does_not_open_the_page_that_is_gone() {
        let mut n = Nav::of_assistant(SectionId::Agents);
        n.focus_search(0);
        n.paste("Освободить место");
        let found: Vec<_> = n.view().results.iter().map(|h| (h.section, h.label)).collect();
        assert!(!found.iter().any(|(s, _)| *s == SectionId::Assistant), "a result opens the removed page: {found:?}");
        n.search_edit(nova_edit::Command::SelectAll);
        n.paste("подписк");
        assert!(n.view().results.iter().any(|h| h.section == SectionId::Agents), "its own sections are found as before");
    }
}
