// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Удалить проект…» in the window (`ui::forget`): the project menu's item
//! opens the card where the menu was; the card's «Удалить» deletes the
//! project as `nova-ctl project delete` does. Esc, «Отмена» or a press
//! anywhere else leaves it; Enter does not delete.

use super::BrainWindow;
use crate::ui::forget::ForgetAct;
use crate::ui::BrainAction;
use nova_app::access::{Role, Spec};
use nova_app::{Cx, Key, KeyEvent};
use nova_brain::project::Popup;
use nova_brain::words::forget as w;
use nova_brain::BrainApp;

/// Where the card opens when no menu placed it (an agent's press).
const FALLBACK: (f32, f32) = (80.0, 80.0);

impl BrainWindow {
    /// A press of «Удалить проект…» or of its card: true when it was one.
    pub(super) fn forget_act(&mut self, action: &BrainAction) -> bool {
        let BrainAction::Forget(act) = action else { return false };
        match act {
            ForgetAct::Ask(id) => {
                let at = match self.app.projects.popup {
                    Some(Popup::Project { at, .. }) => at,
                    _ => FALLBACK,
                };
                self.app.forget_ask(id, at);
            }
            ForgetAct::Confirm => self.app.forget_confirm(),
            ForgetAct::Cancel => self.app.forget_cancel(),
            ForgetAct::Card => {}
        }
        true
    }

    /// A press on `action` while the card is open: anything not its own leaves it.
    pub(super) fn forget_blur(&mut self, action: &BrainAction) {
        if self.app.forgetting().is_some() && !matches!(action, BrainAction::Forget(_)) {
            self.app.forget_cancel();
        }
    }

    /// A key while the card is open: Esc leaves it; the card keeps every
    /// key, so nothing typed lands behind it. True when it took it.
    pub(super) fn forget_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if self.app.forgetting().is_none() {
            return false;
        }
        if k.key == Key::Escape {
            self.app.forget_cancel();
            cx.redraw();
        }
        true
    }
}

/// What «Удалить проект…»'s controls are to a screen reader or an agent.
pub(super) fn spec(app: &BrainApp, act: &ForgetAct) -> Spec {
    let question = app.forgetting().map(|f| f.question()).unwrap_or_default();
    match act {
        ForgetAct::Ask(_) => Spec::called(Role::MenuItem, crate::words::side::delete_project()),
        ForgetAct::Confirm => Spec::called(Role::Button, w::delete()).value(question),
        ForgetAct::Cancel => Spec::called(Role::Button, w::cancel()),
        // The card reads as one panel: its question.
        ForgetAct::Card => Spec::called(Role::Group, question),
    }
}

#[cfg(test)]
mod tests {
    use super::super::stand_in::Service;
    use super::super::tests::{click_on, draw, key, window_on, SIZE};
    use super::super::Launch;
    use crate::ui::forget::ForgetAct;
    use crate::ui::{BrainAction, ProjectAction};
    use nova_agent::wire::{Message, Request};
    use nova_app::Key;
    use nova_brain::{Autonomy, Provider, Role, SessionInfo, State};
    use nova_paint::Prim;

    fn session(id: u64, role: Role, parent: Option<u64>, state: State) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/src/site".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: format!("Ч{id}"), state, agent_session: None, created: id as i64, updated: id as i64, plan: None, role, parent, voice_of: None, project: Some("p1".into()), rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    fn says(prims: &[Prim], text: &str) -> bool {
        prims.iter().any(|p| matches!(p, Prim::Text { text: t, .. } if t.contains(text)))
    }

    #[test]
    fn the_project_menus_item_asks_first_esc_leaves_it_and_the_cards_button_deletes() {
        // The service deletes the project when the test says: «удаляется…» is looked at before its answer.
        let service = Service::holding("forget", |r| matches!(r, Request::DeleteProject { .. }), |r| matches!(r, Request::DeleteProject { .. }).then_some(Message::Ok));
        let (mut w, mut f) = window_on("forget", &Launch::default(), SIZE, service.socket());
        let site = nova_agent::projects::Project { id: "p1".into(), name: "Сайт".into(), folders: vec!["/src/site".into()], ..Default::default() };
        // The sidebar's and the page's projects, as the service listed them.
        let known = nova_brain::tree::Known::default();
        known.set(vec![site.clone()]);
        w.app.grouping = Box::new(nova_brain::tree::ByProjects::new("/home/u", known.clone()));
        w.app.projects = nova_brain::project::ProjectPage::new(known);
        w.app.projects.list = vec![site];
        w.app.sessions = vec![session(1, Role::Dispatcher, None, State::Idle), session(2, Role::Chat, Some(1), State::Working)];
        w.app.show_chat(2);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Project(ProjectAction::Menu("p1".into())));
        let prims = draw(&mut w, &f);
        assert!(says(&prims, "Удалить проект…"), "the menu offers it");
        click_on(&mut w, &BrainAction::Forget(ForgetAct::Ask("p1".into())));
        assert!(w.app.projects.popup.is_none() && w.app.forgetting().is_some(), "the menu gives way to the card");
        let prims = draw(&mut w, &f);
        assert!(says(&prims, "Удалить проект «Сайт»?") && says(&prims, "Его Диспетчер уйдёт в архив"));
        assert!(says(&prims, "Папка остаётся на диске: /src/site") && says(&prims, "Сейчас в проекте идёт работа."));
        assert!(says(&prims, "2 «Ч2» работает и не прервётся"), "who works");
        key(&mut w, Key::Char('x'), false);
        assert!(w.app.composer.draft.text().is_empty(), "nothing typed lands behind the card");
        key(&mut w, Key::Enter, false);
        assert!(w.app.forgetting().is_some() && w.app.note().is_none(), "Enter deletes nothing");
        key(&mut w, Key::Escape, false);
        assert!(w.app.forgetting().is_none() && w.app.note().is_none(), "Esc leaves it");
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Project(ProjectAction::Menu("p1".into())));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Forget(ForgetAct::Ask("p1".into())));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Forget(ForgetAct::Card));
        assert!(w.app.forgetting().is_some(), "a press on the card keeps it");
        click_on(&mut w, &BrainAction::Forget(ForgetAct::Confirm));
        assert!(w.app.forgetting().is_none());
        assert_eq!(w.app.note(), Some("Проект «Сайт» удаляется…"), "asked of the service: {:?}", w.app.status);
        service.answer();
        f.quiet(&mut w);
        assert_eq!(w.app.note(), Some("Проект «Сайт» удалён. Папки и чаты остались."), "the service's answer: {:?}", w.app.status);
    }
}
