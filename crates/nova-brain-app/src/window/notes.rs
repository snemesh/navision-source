// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The comment being written on a line of «Изменения»
//! ([`nova_brain::changes::notes`]) has the keys from when it opens or its
//! field is clicked: Enter keeps it, ⌘Enter keeps it and sends every
//! comment to the agent, Esc puts it away, pasted text goes in the field.
//! A press anywhere else gives the keys back to the chat.

use super::{clip::Place, BrainWindow};
use crate::ui::BrainAction;
use nova_app::{Cx, KeyEvent};
use nova_brain::Key;

impl BrainWindow {
    /// A key, while the comment's field has the keys: true when it took it.
    pub(super) fn note_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if !self.app.changes.notes.editing.as_ref().is_some_and(|e| e.typing) {
            return false;
        }
        match nova_app::edit_key(k) {
            None => return true,
            Some((Key::Enter, mods)) if mods.cmd => self.app.send_notes(),
            Some((Key::Enter, _)) => self.app.changes.notes.save(),
            Some((Key::Escape, _)) => self.app.changes.notes.cancel(),
            Some((key, mods)) => {
                let effect = self.app.changes.notes.key(key, mods);
                self.clip(cx, Place::Note, effect);
            }
        }
        cx.redraw();
        true
    }

    /// Pasted text, while the comment's field has the keys: true when it took it.
    pub(super) fn note_paste(&mut self, text: &str) -> bool {
        let Some(e) = self.app.changes.notes.editing.as_mut().filter(|e| e.typing) else { return false };
        let line: String = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
        e.draft.paste(&line);
        true
    }

    /// A press on `action`: anything but the comment's own takes its keys away.
    pub(super) fn note_blur(&mut self, action: &BrainAction) {
        let own = matches!(action, BrainAction::Pane(id, what) if *id == crate::ui::CHANGES && (what.starts_with("note") || what.starts_with("line:")));
        if let Some(e) = self.app.changes.notes.editing.as_mut().filter(|_| !own) {
            e.typing = false;
        }
    }
}
