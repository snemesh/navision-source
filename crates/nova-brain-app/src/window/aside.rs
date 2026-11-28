// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keys of «/btw»'s card and of the guess in the empty composer, as
//! Claude Code's: Esc closes the card, → (or Tab) takes the guess into the
//! draft, Enter sends it as it is ([`nova_brain::aside`]).

use super::{BrainWindow, Focus};
use nova_app::{Cx, Key, KeyEvent};

impl BrainWindow {
    /// True when the card or the guess took `k`.
    pub(super) fn side_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        let plain = !k.mods.ctrl && !k.mods.alt && !k.mods.logo && !k.mods.shift;
        if !plain || self.focus != Focus::Draft {
            return false;
        }
        match k.key {
            Key::Escape if self.app.shown_aside().is_some() => self.app.close_aside(),
            Key::Escape if self.app.shown_summary().is_some() && !self.app.working() => self.app.close_summary(),
            Key::Right | Key::Tab if self.app.take_next() => {}
            Key::Enter if self.app.take_next() => self.app.send(),
            _ => return false,
        }
        cx.redraw();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{draw, key, window};
    use super::super::Launch;
    use nova_app::Key;

    #[test]
    fn btw_asks_on_the_side_and_esc_closes_its_card() {
        let (mut w, _) = window("aside", &Launch::default());
        w.app.current = Some(3);
        w.app.composer.draft = nova_brain::Draft::new("/btw а что такое PTY?");
        key(&mut w, Key::Enter, false);
        assert!(w.app.composer.draft.text().is_empty(), "the draft went");
        assert_eq!(w.app.shown_aside().map(|a| a.question.as_str()), Some("а что такое PTY?"), "on the side, not to the chat");
        key(&mut w, Key::Escape, false);
        assert!(w.app.shown_aside().is_none(), "Esc closed it");
    }

    // #848: the card's and the bubble's lines were drawn but not in the tree.
    #[test]
    fn a_reader_hears_the_side_answer_where_it_goes_and_what_came_back() {
        use crate::words::ui as words;
        use nova_app::App;
        use nova_brain::{Entry, Item};
        let (mut w, f) = window("aside-said", &Launch::default());
        w.app.current = Some(3);
        w.app.composer.draft = nova_brain::Draft::new("/btw а что такое PTY?");
        key(&mut w, Key::Enter, false);
        let answer = "Псевдотерминал: **пара** устройств.\n\nОдна сторона у программы, другая у терминала.";
        w.app.composer.side.aside.as_mut().unwrap().answer = Some(Ok(answer.into()));
        let labels = |w: &mut super::super::BrainWindow| {
            let prims = draw(w, &f);
            w.access(&prims).into_iter().filter(|n| n.role == nova_app::access::Role::Label).map(|n| n.label).collect::<Vec<_>>()
        };
        let said = labels(&mut w);
        let question = words::aside_brought("а что такое PTY?");
        assert!(said.contains(&question), "the question: {said:?}");
        assert!(said.iter().any(|l| l.starts_with("Псевдотерминал: пара устройств.") && l.ends_with("у терминала.")), "the answer whole, plain: {said:?}");
        assert!(said.iter().any(|l| l == words::aside_note() || l == words::aside_cut()), "{said:?}");
        w.app.carry_aside();
        let said = labels(&mut w);
        assert!(said.iter().any(|l| l == words::aside_carried()), "folded: where the answer goes: {said:?}");
        let carried = nova_brain::aside::Carried::new("а что такое PTY?", "Псевдотерминал.");
        w.app.transcript.push(Entry { seq: 1, at: 0, item: Item::User { relayed: false, aloud: None, delivery: None,
            text: "дальше".into(), attachments: vec![], source: None, aside: Some(carried), reaction: None } });
        assert!(labels(&mut w).contains(&question), "under the bubble: what came back with it");
    }
}
