// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's clipboard, one way for every text place it has: a place
//! that copies or cuts hands its text to [`BrainWindow::clip`], a place that
//! pastes asks there too and the text comes back to that very place
//! ([`BrainWindow::paste_text`]), whichever page opened meanwhile.
//!
//! The places ([`Place`]): the draft, the sidebar's search, «Терминал», the
//! project page's, «Профили»' and «Настроить»'s forms, «Доска проекта»'s fields, the author's and the notes' fields,
//! a chat's name being typed and «Своё время…». The transcript only copies
//! (`keys`). Before, each place carried its clipboard out itself, and a
//! paste went by which page was open: the search dropped ⌘V and ⌘C, and its
//! paste went to the draft (#1285).

use super::BrainWindow;
use nova_app::Cx;
use nova_brain::Effect;

/// A text place of the window that takes pastes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Draft,
    Search,
    Terminal,
    Project,
    Profiles,
    Author,
    Note,
    Rename,
    Snooze,
    /// A field of «Настроить» (`kit`).
    Kit,
    /// A field of «Доска проекта».
    Board,
}

impl BrainWindow {
    /// What `place` asked of the clipboard: its copy (or cut) goes there,
    /// its paste is read and brought back to it. The draft takes the best
    /// of the clipboard (a picture or files become attachments), the rest
    /// its text.
    pub(super) fn clip(&mut self, cx: &mut Cx, place: Place, effect: Option<Effect>) {
        match effect {
            Some(Effect::Copy(text)) => cx.copy(text),
            Some(Effect::Paste) => {
                self.paste_to = Some(place);
                if place == Place::Draft {
                    cx.paste_any();
                } else {
                    cx.paste();
                }
            }
            None => {}
        }
    }

    /// Text from the clipboard (or a drop): to the place whose paste read
    /// it, else to the one that has the keys now.
    pub(super) fn paste_text(&mut self, cx: &mut Cx, text: &str) {
        let place = self.paste_to.take().unwrap_or_else(|| self.place_with_keys());
        match place {
            Place::Draft => self.app.insert(text),
            Place::Search => self.app.search_paste(text),
            Place::Terminal => {
                self.terminal_text(cx, text, true);
            }
            Place::Project => self.project_paste(text),
            Place::Profiles => self.app.profiles.paste(text),
            Place::Author => {
                self.author_paste(text);
            }
            Place::Note => {
                self.note_paste(text);
            }
            Place::Rename => {
                self.rename_paste(text);
            }
            Place::Snooze => {
                self.snooze_paste(text);
            }
            Place::Kit => {
                self.kit_paste(text);
            }
            Place::Board => self.app.board_paste(text),
        }
        cx.redraw();
    }

    /// The text place the keys go to now, in the order `keys` gives them.
    fn place_with_keys(&self) -> Place {
        let app = &self.app;
        if app.renaming().is_some() {
            Place::Rename
        } else if app.snoozing().is_some() {
            Place::Snooze
        } else if app.kit_open() && app.projects.kit.form.focus().is_some() && !self.search_has_keys() {
            Place::Kit
        } else if app.board().open && app.board().focus.is_some() && !self.search_has_keys() {
            Place::Board
        } else if app.profiles.open {
            Place::Profiles
        } else if app.projects.open {
            Place::Project
        } else if app.changes.notes.editing.as_ref().is_some_and(|e| e.typing) {
            Place::Note
        } else if app.forge.author.as_ref().is_some_and(|f| f.typing) {
            Place::Author
        } else if self.terminal_has_keys() {
            Place::Terminal
        } else if self.search_has_keys() {
            Place::Search
        } else {
            Place::Draft
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::window::tests::{key, window};
    use nova_app::{App, Cx, Event, Request};

    fn requests(w: &mut crate::window::BrainWindow, ctrl_v: bool) -> Vec<Request> {
        let cx = key(w, nova_app::Key::Char('v'), ctrl_v);
        cx.requests().to_vec()
    }

    /// Seen 12.11 (#1285): a word copied from an answer and pasted into
    /// the sidebar's search did not show up there — the search dropped ⌘V,
    /// and the text read went to the draft.
    #[test]
    fn a_paste_goes_back_to_the_search_that_asked_for_it() {
        let (mut w, _) = window("clip-search", &Default::default());
        key(&mut w, nova_app::Key::Char('k'), true);
        assert!(w.app.search.is_some(), "⌘K opens the search");
        assert_eq!(requests(&mut w, true), [Request::Paste], "the search reads the clipboard's text");
        w.event(&mut Cx::default(), Event::Paste("Remote Navision".into()));
        assert_eq!(w.app.search_query(), "Remote Navision");
        assert_eq!(w.app.composer.draft.text(), "", "not into the draft");
        // ⌘A ⌘C in the field copies what is typed.
        key(&mut w, nova_app::Key::Char('a'), true);
        let cx = key(&mut w, nova_app::Key::Char('c'), true);
        assert_eq!(cx.requests(), [Request::Copy("Remote Navision".into())]);
    }

    #[test]
    fn a_paste_read_for_the_draft_stays_the_drafts_when_the_search_opens_meanwhile() {
        let (mut w, _) = window("clip-draft", &Default::default());
        assert_eq!(requests(&mut w, true), [Request::PasteAny]);
        key(&mut w, nova_app::Key::Char('k'), true);
        w.event(&mut Cx::default(), Event::Paste("текст".into()));
        assert_eq!(w.app.composer.draft.text(), "текст");
        assert_eq!(w.app.search_query(), "");
    }
}
