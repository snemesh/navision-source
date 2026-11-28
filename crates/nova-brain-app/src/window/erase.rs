// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Удалить навсегда» in the window (`ui::erase`): the first press — a
//! chat menu's item, «Задачи»'s button of an archived task, the trash of
//! the search's archived line or a right press on it — opens the card
//! where it was pressed; the card's «Удалить навсегда» erases. Esc,
//! «Отмена» or a press anywhere else leaves it; Enter does not erase.

use super::BrainWindow;
use crate::ui::erase::EraseAct;
use crate::ui::BrainAction;
use nova_app::access::{Role, Spec};
use nova_app::{Cx, Key, KeyEvent};
use nova_brain::project::Popup;
use nova_brain::words::erase as w;
use nova_brain::BrainApp;

/// Where the card opens whose control was not drawn (an agent's press).
const FALLBACK: (f32, f32) = (80.0, 80.0);

impl BrainWindow {
    /// A press of «Удалить навсегда» or its card: true when it was one.
    pub(super) fn erase_act(&mut self, action: &BrainAction) -> bool {
        let BrainAction::Erase(act) = action else { return false };
        match act {
            EraseAct::Ask(id) => {
                let id = *id;
                self.erase_ask(id, action);
            }
            EraseAct::Confirm => self.app.erase_confirm(&crate::ui::sidebar::clock()),
            EraseAct::Cancel => self.app.erase_cancel(),
            EraseAct::Card => {}
        }
        true
    }

    /// The card for chat `id`, by what was `pressed`: where the chat's
    /// menu was (it closes), else under the control pressed.
    pub(super) fn erase_ask(&mut self, id: u64, pressed: &BrainAction) {
        let at = match self.app.projects.popup {
            Some(Popup::Chat { at, .. }) => at,
            _ => self.place_of(pressed).map_or(FALLBACK, |r| (r.x, r.y + r.h + 4.0)),
        };
        self.app.erase_ask(id, at);
    }

    /// A press on `action` while the card is open: anything not its own leaves it.
    pub(super) fn erase_blur(&mut self, action: &BrainAction) {
        if self.app.erasing().is_some() && !matches!(action, BrainAction::Erase(_)) {
            self.app.erase_cancel();
        }
    }

    /// A key while the card is open: Esc leaves it; the card keeps every
    /// key, so nothing typed lands behind it. True when it took it.
    pub(super) fn erase_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if self.app.erasing().is_none() {
            return false;
        }
        if k.key == Key::Escape {
            self.app.erase_cancel();
            cx.redraw();
        }
        true
    }

    /// A right press at `pos` on a closed chat the search found: the card. True when it was one.
    pub(super) fn erase_at(&mut self, pos: (f32, f32)) -> bool {
        let (x, y) = pos;
        let inside = |r: &nova_app::RectF| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h;
        let found = self.hits.iter().rev().filter(|h| inside(&h.rect)).find_map(|h| match h.action {
            BrainAction::ShowArchived(id) => Some(id),
            _ => None,
        });
        let Some(id) = found else { return false };
        self.app.erase_ask(id, pos);
        true
    }
}

/// What «Удалить навсегда»'s controls are to a screen reader or an agent.
pub(super) fn spec(app: &BrainApp, act: &EraseAct) -> Spec {
    match act {
        EraseAct::Ask(_) => Spec::called(Role::MenuItem, w::delete_forever()),
        EraseAct::Confirm => Spec::called(Role::Button, w::delete()).value(app.erasing().map(|a| w::ask(&a.title)).unwrap_or_default()),
        EraseAct::Cancel => Spec::called(Role::Button, w::cancel()),
        // The card reads as one panel: its question.
        EraseAct::Card => Spec::called(Role::Group, app.erasing().map(|a| w::ask(&a.title)).unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click_on, draw, key, window};
    use super::super::Launch;
    use crate::ui::chat_menu::ChatAct;
    use crate::ui::erase::EraseAct;
    use crate::ui::TasksAction;
    use crate::ui::{BrainAction, BrainHit};
    use nova_anim::RectF;
    use nova_agent::erase::Erased;
    use nova_app::{App, Cx, Key};
    use nova_brain::{Autonomy, Provider, Role, SessionInfo, State};
    use nova_brain::erase::{Answer, Eraser};
    use nova_agent::Waker;
    use nova_paint::Prim;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex};

    /// The service's stand-in: a deletion is answered only when the test
    /// says, so what the window shows before and after does not race a
    /// thread (#991).
    #[derive(Clone, Default)]
    struct Held(Arc<Mutex<Vec<Asked>>>);

    /// A deletion asked: the chat, where its answer goes, what wakes the window.
    type Asked = (u64, Sender<Answer>, Waker);

    impl Eraser for Held {
        fn erase(&self, id: u64, wake: Waker) -> Receiver<Answer> {
            let (tx, rx) = channel();
            self.0.lock().unwrap().push((id, tx, wake));
            rx
        }
    }

    impl Held {
        /// The chats asked to be erased, not answered yet.
        fn asked(&self) -> Vec<u64> {
            self.0.lock().unwrap().iter().map(|(id, ..)| *id).collect()
        }

        /// The first deletion asked gets `got`, and the window is woken as the service's answer wakes it.
        fn answer(&self, got: Answer) {
            let (_, tx, wake) = self.0.lock().unwrap().remove(0);
            tx.send(got).unwrap();
            wake();
        }
    }

    fn chat(id: u64, title: &str) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/r/.nova/worktrees/s1".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: title.into(), state: State::Idle, agent_session: None, created: id as i64, updated: id as i64, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    fn says(prims: &[Prim], text: &str) -> bool {
        prims.iter().any(|p| matches!(p, Prim::Text { text: t, .. } if t.contains(text)))
    }

    #[test]
    fn the_menus_item_asks_first_esc_leaves_it_and_the_cards_button_erases() {
        let (mut w, f) = window("erase", &Launch::default());
        let service = Held::default();
        w.app.erase_through(service.clone());
        w.app.sessions = vec![chat(1, "Сайт"), chat(2, "Диски")];
        w.app.show_chat(1);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Chat(ChatAct::Menu(1)));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Erase(EraseAct::Ask(1)));
        assert!(w.app.projects.popup.is_none() && w.app.erasing().is_some(), "the menu gives way to the card");
        let prims = draw(&mut w, &f);
        assert!(says(&prims, "Удалить «Сайт» навсегда?") && says(&prims, "Рабочая папка s1 и ветка nova/s1") && says(&prims, "Вернуть будет нельзя."));
        key(&mut w, Key::Char('x'), false);
        assert!(w.app.composer.draft.text().is_empty(), "nothing typed lands behind the card");
        key(&mut w, Key::Enter, false);
        assert!(w.app.erasing().is_some() && w.app.sessions.len() == 2, "Enter does not erase");
        key(&mut w, Key::Escape, false);
        assert!(w.app.erasing().is_none() && w.app.sessions.len() == 2, "Esc leaves it");
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Chat(ChatAct::Menu(1)));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Erase(EraseAct::Ask(1)));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Erase(EraseAct::Card));
        assert!(w.app.erasing().is_some(), "a press on the card keeps it");
        click_on(&mut w, &BrainAction::Erase(EraseAct::Confirm));
        assert!(w.app.erasing().is_none());
        assert_eq!(w.app.sessions.iter().map(|s| s.id).collect::<Vec<_>>(), [2], "the second press: gone from the list");
        assert_ne!(w.app.current, Some(1));
        assert_eq!(w.app.note(), Some("«Сайт» удаляется…"), "the press tells it is under way");
        assert_eq!(service.asked(), [1], "the service is asked");
        // The service answers: the note says what went.
        service.answer(Ok(Erased { id: 1, title: "Сайт".into(), removed: Vec::new(), kept: Vec::new(), freed: 2_000_000 }));
        let mut cx = Cx::default();
        w.wake(&mut cx);
        assert!(cx.redraws(), "its answer shows");
        assert_eq!(w.app.note(), Some("«Сайт» удалён навсегда, освобождено 2,00 МБ."));
        assert!(service.asked().is_empty(), "answered");
    }

    #[test]
    fn an_archived_task_and_the_searchs_closed_chat_open_the_card_too() {
        let (mut w, _theme) = window("erase-archive", &Launch::default());
        w.app.tasks.archive = vec![chat(7, "Демо")];
        assert!(w.tasks_act(&BrainAction::Tasks(TasksAction::Delete(7))));
        assert_eq!(w.app.erasing().map(|a| (a.id, a.open)), Some((7, false)), "archived: not closed first");
        w.app.erase_cancel();
        w.hits = vec![BrainHit { rect: RectF::new(0.0, 100.0, 200.0, 30.0), action: BrainAction::ShowArchived(7), glass: false }];
        assert!(!w.erase_at((10.0, 10.0)), "beside the line: no card");
        assert!(w.erase_at((10.0, 110.0)));
        assert_eq!(w.app.erasing().map(|a| (a.id, a.at)), Some((7, (10.0, 110.0))), "where the right press was");
    }
}
