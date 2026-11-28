// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keyboard in the window: «Разговор»'s key first, then the page or
//! the list that has the keys (profiles, «Терминал», the menu, the search, completion),
//! then a chip or a sidebar row Tab gave the keys to (`keyed`), then the
//! chat: ⌘A and ⌘C go to the part last clicked, anything else to the
//! draft, which takes the keyboard back.

use super::{clip::Place, BrainWindow, Focus};
use nova_app::{Cx, KeyEvent};
use nova_brain::Key;
use nova_edit::Command;

impl BrainWindow {
    /// A page is drawn in place of the chat ([`crate::ui`]'s pages): the chat's own keys wait.
    fn page_shown(&self) -> bool {
        let a = &self.app;
        a.board().open || a.reclaim().open || a.profiles.open || a.projects.open || a.kit_open() || a.tasks.open
    }

    pub(super) fn key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        // «Разговор» first: whatever has the keys, ⌘⇧R reaches it.
        if super::talk::is_talk_key(k) {
            self.app.toggle_talk();
            cx.redraw();
            return;
        }
        // Ctrl+Tab goes to the next chat whatever has the keys, the terminal too.
        if self.step_key(cx, k) {
            return;
        }
        // «Итог» of the chat shown, whatever has the keys but a page.
        if super::summary::is_summary_key(k) && self.app.current.is_some() && !self.page_shown() {
            self.app.toggle_summary();
            cx.redraw();
            return;
        }
        if self.autopilot_key(cx, k) {
            return;
        }
        if self.erase_key(cx, k) || self.forget_key(cx, k) || self.archive_key(cx, k) || self.rename_key(cx, k) || self.snooze_key(cx, k) {
            return;
        }
        // The search over the page has the keys: a letter is the query's,
        // not the start of a message to the dispatcher.
        // A chip or a sidebar row Tab gave the keys to (`keyed`), unless its menu is open.
        if !self.app.menu.open && self.keyed_key(cx, k) {
            return;
        }
        if self.app.board().open && !self.search_has_keys() && self.board_key(cx, k) {
            return;
        }
        if self.app.reclaim().open && !self.search_has_keys() && self.reclaim_key(cx, k) {
            return;
        }
        if self.app.kit_open() && !self.search_has_keys() && self.kit_key(cx, k) {
            return;
        }
        if self.app.tasks.open && !self.search_has_keys() && self.tasks_key(cx, k) {
            return;
        }
        if self.app.profiles.open {
            return self.profiles_key(cx, k);
        }
        if self.app.projects.open {
            return self.project_key(cx, k);
        }
        if self.note_key(cx, k) {
            return;
        }
        if self.author_key(cx, k) {
            return;
        }
        // A project's menu over the chat: any key closes it, Esc only that.
        // A modifier alone does not: it may be on its way to ⇧⊞4, which
        // must find the menu still open.
        if k.key != nova_app::Key::Other && self.app.projects.popup.take().is_some() {
            cx.redraw();
            if k.key == nova_app::Key::Escape {
                return;
            }
        }
        // An open menu has the arrows, Enter and Esc (`menu`).
        if self.menu_key(cx, k) {
            return;
        }
        // The terminal has every other key while it has the keys: Esc and
        // Ctrl keys are its programs'.
        if self.terminal_key(cx, k) {
            return;
        }
        if self.search_key(cx, k) || self.list_key(cx, k) {
            return;
        }
        // «/btw»'s card and the guess in the empty draft (Esc, Tab, Enter).
        if self.side_key(cx, k) {
            return;
        }
        // Tab gives the keys to the chips and the sidebar (#729).
        if self.tab_away(cx, k) {
            return;
        }
        let Some((key, mods)) = nova_app::edit_key(k) else { return };
        if self.focus == Focus::Transcript && self.transcript_key(cx, nova_edit::command(key, mods)) {
            return;
        }
        // Esc with nothing to stop and nothing to answer lets go of the
        // selections. A card of the service's waits while its agent rests
        // (a dispatcher's ask to archive, #1102): Esc says «Оставить» to it.
        if key == Key::Escape && !self.app.working() && self.app.waiting().is_none() {
            self.selection.clear();
            self.app.composer.draft.deselect();
            cx.redraw();
            return;
        }
        if key != Key::Escape {
            self.focus = Focus::Draft;
            self.selection.clear();
        }
        let layout = self.draft.layout(&self.app.composer.draft);
        // A picture or files on the clipboard become attachments (`clip`).
        let effect = self.app.key(key, mods, &layout);
        self.clip(cx, Place::Draft, effect);
        cx.redraw();
    }

    /// ⌘A and ⌘C over the transcript: true when it took the key.
    fn transcript_key(&mut self, cx: &mut Cx, command: Option<Command>) -> bool {
        match command {
            // An empty chat has nothing to select: the draft takes it.
            Some(Command::SelectAll) if self.selection.select_all() => {
                cx.redraw();
                true
            }
            Some(Command::Copy) => {
                if let Some(text) = self.selection.text() {
                    cx.copy(text);
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::window::tests::{key, window};
    use nova_brain::{Approval, Entry, Event, Item};

    /// Seen on the stand 2026-11-11: «Оставить Esc» on a dispatcher's ask
    /// to archive, and Esc did nothing — its agent rests, and Esc only let
    /// go of the selections.
    #[test]
    fn esc_keeps_the_tasks_of_an_ask_to_archive_while_the_dispatcher_rests() {
        let (mut w, _) = window("esc-archive", &Default::default());
        let asked = [nova_brain::archive_ask::Asked { id: 5, title: "README".into() }];
        let card = Approval { id: "archive-1".into(), tool: nova_brain::archive_ask::tool(&asked), reason: None };
        w.app.transcript.push(Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Approval(card) } });
        w.app.pending.insert("archive-1".into());
        w.app.current = Some(1);
        assert!(!w.app.working());
        key(&mut w, nova_app::Key::Escape, false);
        assert!(w.app.waiting().is_none(), "answered «Оставить»");
    }
}
