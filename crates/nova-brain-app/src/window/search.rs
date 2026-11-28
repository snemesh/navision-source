// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar's search in the window: ⌘K opens and closes it, a press on
//! «Поиск» opens it or gives its field the keys, a press in the chat takes them away
//! (the search stays open with what is typed, as a field on macOS keeps
//! its text). While it has the keys they go to it ([`nova_brain::search`]),
//! its copies and pastes too (`clip`).

use super::{clip::Place, BrainWindow, Focus};
use crate::ui::clock;
use nova_app::{Cx, KeyEvent};

impl BrainWindow {
    /// ⌘K, or any key while the search has the keys: true when the search took it.
    pub(super) fn search_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        let command_k = matches!(nova_app::edit_key(k), Some((nova_edit::Key::Char(c), mods)) if mods.cmd && !mods.shift && !mods.alt && nova_edit::latin(c) == 'k');
        if command_k {
            self.toggle_search();
            self.app.scroll.sidebar = 0.0;
            cx.redraw();
            return true;
        }
        if !self.search_has_keys() {
            return false;
        }
        let Some((key, mods)) = nova_app::edit_key(k) else { return true };
        let (taken, effect) = self.app.search_key(key, mods, &clock());
        self.clip(cx, Place::Search, effect);
        self.search_closed();
        cx.redraw();
        taken
    }

    /// The search is open and the keys are its: opened last, or its field
    /// pressed since.
    pub(super) fn search_has_keys(&self) -> bool {
        self.app.search.is_some() && self.focus == Focus::Search
    }

    /// ⌘K: the search opens with the keys; open, it closes — or, when the
    /// chat has the keys, gets them back.
    pub(super) fn toggle_search(&mut self) {
        if self.app.search.is_none() || self.focus == Focus::Search {
            self.app.toggle_search();
        }
        self.focus_search();
    }

    /// A press on the search's place in the sidebar: it opens, or, open,
    /// its field takes the keys (a second press does not close it under
    /// the caret, #1285).
    pub(super) fn press_search(&mut self) {
        if self.app.search.is_none() {
            self.app.toggle_search();
        }
        self.focus_search();
    }

    /// The keys to the search while it is open, else back to the draft.
    pub(super) fn focus_search(&mut self) {
        if self.app.search.is_some() {
            self.focus = Focus::Search;
            self.selection.clear();
        } else {
            self.search_closed();
        }
    }

    /// The search closed (Esc, ⏎): the draft has the keys again.
    pub(super) fn search_closed(&mut self) {
        if self.app.search.is_none() && self.focus == Focus::Search {
            self.focus = Focus::Draft;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::window::tests::{answer, click, draw, key, text_at};
    use nova_app::App;
    use nova_app::Request;

    /// A word selected in an answer while the search is open: ⌘C copies
    /// the word, not the search's field (#1285).
    #[test]
    fn a_press_in_the_chat_takes_the_keys_from_the_open_search() {
        let (mut w, f, prims) = answer("search-keys", "Это Remote Navision сервер.");
        key(&mut w, nova_app::Key::Char('k'), true);
        for c in "nova".chars() {
            key(&mut w, nova_app::Key::Char(c), false);
        }
        assert_eq!(w.app.search_query(), "nova");
        let ((x, y), size) = text_at(&prims, "Это Remote Navision сервер.");
        let at = (x + 6.0 * size * 0.55, y + size / 2.0);
        w.event(&mut nova_app::Cx::default(), nova_app::Event::Press { pos: at, button: nova_app::Button::Left, clicks: 2, mods: Default::default() });
        draw(&mut w, &f);
        let cx = key(&mut w, nova_app::Key::Char('c'), true);
        assert_eq!(cx.requests(), [Request::Copy("Remote".into())], "the word, not the query");
        assert_eq!(w.app.search_query(), "nova", "the search stays open with its query");
        // A press on its field gives the keys back, the query kept.
        let field = w.hits.iter().find(|h| h.action == crate::ui::BrainAction::Search).map(|h| (h.rect.x + 20.0, h.rect.y + h.rect.h / 2.0)).expect("the search's field");
        click(&mut w, field);
        assert!(w.app.search.is_some(), "a press on the open field keeps it open");
        key(&mut w, nova_app::Key::Char('s'), false);
        assert_eq!(w.app.search_query(), "novas");
    }
}
