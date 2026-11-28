// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Итог»'s key in the window: ⌘⇧I shows or hides the summary of the chat
//! shown, as the header's button does (`ui::summary`).

use nova_app::KeyEvent;

/// ⌘⇧I.
pub(super) fn is_summary_key(k: &KeyEvent) -> bool {
    match nova_app::edit_key(k) {
        Some((nova_edit::Key::Char(c), mods)) => mods.cmd && mods.shift && !mods.alt && nova_edit::latin(c) == 'i',
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{draw, window};
    use super::super::Launch;
    use crate::ui::{summary::SummaryAct, BrainAction};
    use nova_brain::{Provider, SessionInfo, State};

    fn has(w: &super::super::BrainWindow, act: SummaryAct) -> bool {
        w.hits.iter().any(|h| h.action == BrainAction::Summary(act.clone()))
    }

    #[test]
    fn the_header_has_its_button_and_a_press_opens_the_card() {
        let (mut w, f) = window("summary", &Launch::default());
        let chat: SessionInfo = serde_json::from_value(serde_json::json!({ "id": 3, "provider": Provider::CLAUDE, "cwd": "/srv", "title": "Блог", "state": State::Idle })).unwrap();
        w.app.sessions.push(chat);
        w.app.current = Some(3);
        draw(&mut w, &f);
        assert!(has(&w, SummaryAct::Toggle), "«Итог» in the header");
        w.app.toggle_summary();
        draw(&mut w, &f);
        assert!(w.app.shown_summary().is_some() && has(&w, SummaryAct::Close), "the card with its ×");
        w.app.close_summary();
        draw(&mut w, &f);
        assert!(!has(&w, SummaryAct::Close));
    }

    /// Ревью-2: ⌘⇧I над страницей «Задачи» (ключ «Итога» «у всего, кроме страницы»)
    /// не открывает итог чата, скрытого под ней.
    #[test]
    fn review2_the_summary_key_over_the_tasks_page_leaves_the_hidden_chat_alone() {
        let (mut w, f) = window("summary-page", &Launch::default());
        let chat = serde_json::json!({ "id": 3, "provider": Provider::CLAUDE, "cwd": "/srv", "title": "Блог", "state": State::Idle });
        w.app.sessions.push(serde_json::from_value::<SessionInfo>(chat).unwrap());
        w.app.current = Some(3);
        w.app.open_tasks_page();
        draw(&mut w, &f);
        use nova_app::App as _;
        let mut cx = nova_app::Cx::default();
        let mods = nova_app::Mods { ctrl: true, shift: true, ..Default::default() };
        w.event(&mut cx, nova_app::Event::Key(nova_app::KeyEvent { key: nova_app::Key::Char('i'), mods, text: None, repeat: false }));
        assert!(w.app.tasks_page_open(), "the page stays");
        assert!(w.app.shown_summary().is_none(), "the summary of chat 3 under the page is opened");
    }
}
