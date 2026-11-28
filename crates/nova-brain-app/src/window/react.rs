// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The reaction bar over text selected in an answer ([`crate::ui::react`]):
//! when it shows (letters of an answer selected, the button let go), how
//! far in it is as it appears, and what a click on an emoji does — the
//! reaction goes to the chat ([`nova_brain::BrainApp::react`]) with the
//! text as ⌘C copies it and the entry it is from, and the selection goes.
//! Its appearing (`ui::react::Bar`, kept in the transcript's rows) moves
//! only while it is under way (`animating`).

use super::BrainWindow;
use crate::ui::react::target;

impl BrainWindow {
    /// The answer a reaction would be on ([`target`]).
    fn react_target(&self) -> Option<u64> {
        target(&self.selection, &self.app.transcript)
    }

    /// Emoji `i` of the bar on the selected text: true when it went.
    pub(super) fn react(&mut self, i: usize) -> bool {
        let (Some((emoji, _)), Some(text), Some(entry)) = (nova_brain::react::SET.get(i), self.selection.text(), self.react_target()) else { return false };
        let sent = self.app.react(emoji, &text, entry);
        if sent {
            self.selection.clear();
            self.rows.react.hide();
            self.stop = None;
        }
        sent
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{answer, click, draw, spot, text_at};
    use crate::ui::BrainAction;
    use nova_app::{App, Button, Cx, Event, Prim};

    fn bar_drawn(prims: &[Prim]) -> bool {
        prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id.contains("react-bar")))
    }

    #[test]
    fn a_word_selected_in_an_answer_gets_the_bar_and_an_emoji_sends_it() {
        let (mut w, f, prims) = answer("react", "Сравнение лучше таблицей.");
        assert!(!bar_drawn(&prims), "nothing selected: no bar");
        let ((x, y), size) = text_at(&prims, "Сравнение лучше таблицей.");
        let at = (x + 2.0 * size * 0.55, y + size / 2.0);
        w.event(&mut Cx::default(), Event::Press { pos: at, button: Button::Left, clicks: 2, mods: Default::default() });
        w.event(&mut Cx::default(), Event::Release { pos: at, button: Button::Left, mods: Default::default() });
        let prims = draw(&mut w, &f);
        assert!(bar_drawn(&prims), "a word of the answer selected: the bar");
        assert_eq!(w.hits.iter().filter(|h| matches!(h.action, BrainAction::React(_))).count(), nova_brain::react::SET.len());
        assert!(w.rows.react.moving(w.rows.react.now), "it appears, as of the frame drawn");
        assert_eq!(w.react_target(), Some(1));
        w.app.scroll.stick = false;
        let at = spot(&w, &BrainAction::React(0));
        click(&mut w, at);
        assert_eq!(w.selection.text(), None, "sent: the selection goes");
        assert!(w.app.scroll.stick, "the chat goes down to the answer");
        assert!(!bar_drawn(&draw(&mut w, &f)), "and the bar with it");
    }

    #[test]
    fn no_bar_while_the_button_is_down_or_over_the_users_own_words() {
        let (mut w, f, prims) = answer("react-held", "Сравнение лучше таблицей.");
        let ((x, y), size) = text_at(&prims, "Сравнение лучше таблицей.");
        w.event(&mut Cx::default(), Event::Press { pos: (x, y + size / 2.0), button: Button::Left, clicks: 1, mods: Default::default() });
        w.event(&mut Cx::default(), Event::Motion { pos: (x + 60.0, y + size / 2.0), mods: Default::default() });
        draw(&mut w, &f);
        assert!(!bar_drawn(&draw(&mut w, &f)), "still selecting");
        w.app.transcript[0].item = nova_brain::Item::user("Сравнение лучше таблицей.");
        w.event(&mut Cx::default(), Event::Release { pos: (x + 60.0, y + size / 2.0), button: Button::Left, mods: Default::default() });
        draw(&mut w, &f);
        assert_eq!(w.react_target(), None, "the user's own message takes no reaction");
    }

    #[test]
    fn a_drag_let_go_over_an_answer_redraws_and_the_bar_is_there() {
        let (mut w, f, prims) = answer("react-drag", "Сравнение лучше таблицей.");
        let ((x, y), size) = text_at(&prims, "Сравнение лучше таблицей.");
        let (from, to) = ((x + 3.0, y + size / 2.0), (x + 60.0, y + size / 2.0));
        w.event(&mut Cx::default(), Event::Press { pos: from, button: Button::Left, clicks: 1, mods: Default::default() });
        w.event(&mut Cx::default(), Event::Motion { pos: to, mods: Default::default() });
        draw(&mut w, &f);
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Release { pos: to, button: Button::Left, mods: Default::default() });
        assert!(cx.redraws(), "let go: a frame with the bar is asked for at once");
        assert!(bar_drawn(&draw(&mut w, &f)));
    }
}
