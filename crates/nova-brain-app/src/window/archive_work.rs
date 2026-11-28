// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The archive of work in the window (`ui::archive_work`): «×» on a chat's
//! row, «Убрать в архив» in its menu and «В архив» elsewhere archive at
//! once what rests; with work in the tree the card opens where the press
//! was, and only its «В архив» archives. Esc, «Оставить» or a press
//! anywhere else leaves it; Enter does not archive.

use super::BrainWindow;
use crate::ui::archive_work::ArchiveAct;
use crate::ui::BrainAction;
use nova_app::access::{Role, Spec};
use nova_app::{Cx, Key, KeyEvent};
use nova_brain::project::Popup;
use nova_brain::words::archive as w;
use nova_brain::BrainApp;

impl BrainWindow {
    /// A press of «×» or of the card: true when it was one.
    pub(super) fn archive_act(&mut self, action: &BrainAction) -> bool {
        match action {
            BrainAction::Close(id) => self.archive_ask(*id, action),
            BrainAction::ArchiveWork(ArchiveAct::Confirm) => self.app.archive_confirm(),
            BrainAction::ArchiveWork(ArchiveAct::Keep) => self.app.archive_cancel(),
            BrainAction::ArchiveWork(ArchiveAct::Card) => {}
            _ => return false,
        }
        true
    }

    /// Archive chat `id` by what was `pressed`; a card it needs stands
    /// where the chat's menu was, else under the control pressed.
    pub(super) fn archive_ask(&mut self, id: u64, pressed: &BrainAction) {
        let at = match self.app.projects.popup {
            Some(Popup::Chat { at, .. }) => Some(at),
            _ => self.place_of(pressed).map(|r| (r.x, r.y + r.h + 4.0)),
        };
        self.app.close_at(id, at);
    }

    /// A press on `action` while the card is open: anything not its own leaves it.
    pub(super) fn archive_blur(&mut self, action: &BrainAction) {
        if self.app.archive_asking().is_some() && !matches!(action, BrainAction::ArchiveWork(_)) {
            self.app.archive_cancel();
        }
    }

    /// A key while the card is open: Esc leaves it; the card keeps every
    /// key, so nothing typed lands behind it and Enter archives nothing.
    pub(super) fn archive_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if self.app.archive_asking().is_none() {
            return false;
        }
        if k.key == Key::Escape {
            self.app.archive_cancel();
            cx.redraw();
        }
        true
    }
}

/// What the card's controls are to a screen reader or an agent.
pub(super) fn spec(app: &BrainApp, act: &ArchiveAct) -> Spec {
    let question = app.archive_asking().map(|a| a.question()).unwrap_or_default();
    match act {
        ArchiveAct::Confirm => Spec::called(Role::Button, w::archive()).value(question),
        ArchiveAct::Keep => Spec::called(Role::Button, w::keep()),
        // The card reads as one panel: its question.
        ArchiveAct::Card => Spec::called(Role::Group, question),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click_on, draw, key, window};
    use super::super::Launch;
    use crate::ui::archive_work::ArchiveAct;
    use crate::ui::chat_menu::ChatAct;
    use crate::ui::BrainAction;
    use nova_app::Key;
    use nova_brain::{Autonomy, Provider, Role, SessionInfo, State};
    use nova_paint::Prim;

    fn chat(id: u64, parent: Option<u64>, state: State, title: &str) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: title.into(), state, agent_session: None, created: id as i64, updated: id as i64, plan: None, role: Role::Chat, parent, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    fn says(prims: &[Prim], text: &str) -> bool {
        prims.iter().any(|p| matches!(p, Prim::Text { text: t, .. } if t.contains(text)))
    }

    #[test]
    fn archiving_a_tree_at_work_asks_esc_and_enter_keep_it_and_the_cards_button_archives() {
        let (mut w, f) = window("archive-work", &Launch::default());
        w.app.sessions = vec![chat(1, None, State::Idle, "Диспетчер"), chat(2, Some(1), State::Working, "Сборка"), chat(3, Some(1), State::Waiting, ""), chat(4, None, State::Idle, "Почта")];
        w.app.show_chat(1);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Chat(ChatAct::Menu(1)));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Chat(ChatAct::Close(1)));
        assert!(w.app.projects.popup.is_none() && w.app.archive_asking().is_some(), "the menu gives way to the card");
        let prims = draw(&mut w, &f);
        let card = w.app.archive_asking().cloned().unwrap();
        assert_eq!(card.question(), "Под ним работают 2 задачи. Убрать в архив вместе с ними?");
        assert!(says(&prims, "Под ним работают 2 задачи."), "the question is drawn");
        assert!(says(&prims, "2 «Сборка» работает") && says(&prims, "3 ждёт вашего ответа"), "who works");
        assert!(says(&prims, "Оставить") && says(&prims, "В архив"));
        key(&mut w, Key::Char('x'), false);
        assert!(w.app.composer.draft.text().is_empty(), "nothing typed lands behind the card");
        key(&mut w, Key::Enter, false);
        assert!(w.app.archive_asking().is_some() && w.app.sessions.len() == 4, "Enter archives nothing");
        key(&mut w, Key::Escape, false);
        assert!(w.app.archive_asking().is_none() && w.app.sessions.len() == 4, "Esc = «Оставить»");
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Close(1));
        assert!(w.app.archive_asking().is_some(), "the row's «×» asks too");
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ArchiveWork(ArchiveAct::Card));
        assert!(w.app.archive_asking().is_some(), "a press on the card keeps it");
        click_on(&mut w, &BrainAction::ArchiveWork(ArchiveAct::Keep));
        assert!(w.app.archive_asking().is_none() && w.app.sessions.len() == 4, "«Оставить»");
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Close(1));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ArchiveWork(ArchiveAct::Confirm));
        assert!(w.app.archive_asking().is_none());
        assert_eq!(w.app.sessions.iter().map(|s| s.id).collect::<Vec<_>>(), [2, 3, 4], "«В архив»: it goes (its tasks with it, by the service)");
        w.app.show_chat(4);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Close(4));
        assert!(w.app.archive_asking().is_none(), "a chat at rest goes at once");
        assert!(!w.app.sessions.iter().any(|s| s.id == 4));
    }
}
