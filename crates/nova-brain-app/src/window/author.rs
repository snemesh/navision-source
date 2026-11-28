// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The commit author's form in «Изменения» ([`nova_brain::forge::author`])
//! has the keys from when it opens or a field of it is clicked: Tab moves
//! between its fields, Enter saves, Esc puts it away, pasted text goes in
//! the field. A press anywhere else gives the keys back to the chat.

use super::{clip::Place, BrainWindow};
use crate::ui::BrainAction;
use nova_app::{Cx, KeyEvent};
use nova_brain::Key;

impl BrainWindow {
    /// A key, while the form has the keys: true when it took it.
    pub(super) fn author_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if !self.app.forge.author.as_ref().is_some_and(|f| f.typing) {
            return false;
        }
        let key = if k.key == nova_app::Key::Tab { None } else { nova_app::edit_key(k) };
        match key {
            None if k.key == nova_app::Key::Tab => self.app.forge.author.iter_mut().for_each(|f| f.tab()),
            None => return true,
            Some((Key::Enter, _)) => self.app.forge_author_save(),
            Some((Key::Escape, _)) => self.app.forge_author_cancel(),
            Some((key, mods)) => {
                let effect = self.app.forge.author.as_mut().and_then(|f| f.key(key, mods));
                self.clip(cx, Place::Author, effect);
            }
        }
        cx.redraw();
        true
    }

    /// Pasted text, while the form has the keys: true when it took it.
    pub(super) fn author_paste(&mut self, text: &str) -> bool {
        let Some(form) = self.app.forge.author.as_mut().filter(|f| f.typing) else { return false };
        form.paste(text);
        true
    }

    /// A press on `action`: anything but the form's own takes its keys away.
    pub(super) fn author_blur(&mut self, action: &BrainAction) {
        let own = matches!(action, BrainAction::Pane(id, what) if *id == crate::ui::CHANGES && what.starts_with("author"));
        if let Some(form) = self.app.forge.author.as_mut().filter(|_| !own) {
            form.typing = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::window;
    use super::super::Launch;
    use nova_app::{App, Cx, Event, KeyEvent, Mods};
    use nova_brain::forge::author::{Author, AuthorForm};

    fn press(w: &mut super::BrainWindow, key: nova_app::Key) {
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key, mods: Mods::default(), text: None, repeat: false }));
    }

    #[test]
    fn the_form_takes_typing_and_erasing_until_a_press_elsewhere() {
        let (mut w, _) = window("author-keys", &Launch::default());
        w.app.forge.author = Some(AuthorForm::new(Author { name: "владелец".into(), email: String::new() }));
        w.app.forge.author.as_mut().unwrap().focus = nova_brain::forge::author::AuthorField::Name;
        let name = |w: &super::BrainWindow| w.app.forge.author.as_ref().unwrap().name.text().to_string();
        w.app.forge.author.as_mut().unwrap().name.place("владелец".len(), false);
        press(&mut w, nova_app::Key::Char('X'));
        assert_eq!(name(&w), "владелецX");
        press(&mut w, nova_app::Key::Backspace);
        assert_eq!(name(&w), "владелец", "⌫ erases in the field");
        assert!(w.app.composer.draft.text().is_empty(), "the chat got none of it");
        w.author_blur(&crate::ui::BrainAction::Composer);
        press(&mut w, nova_app::Key::Char('a'));
        assert_eq!(name(&w), "владелец", "a press in the chat: its keys");
    }
}
