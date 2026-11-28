// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's «Автопилот» in the window (`ui::autopilot`): the
//! header's button turns it off at once and, off, opens the card under
//! itself; the card's «Включить» turns it on. Esc, «Отмена» or a press
//! anywhere else leaves it off; Enter does not turn it on — handing one's
//! decisions over takes a press on the button that says so.

use super::BrainWindow;
use crate::ui::autopilot::AutopilotAct;
use crate::ui::BrainAction;
use nova_app::access::{Role, Spec};
use nova_app::{Cx, Key, KeyEvent};
use nova_brain::words::autopilot as w;
use nova_brain::BrainApp;

/// Where the card opens when its button was not drawn (an agent's press).
const FALLBACK: (f32, f32) = (80.0, 80.0);

impl BrainWindow {
    /// A press of the button or its card: true when it was one.
    pub(super) fn autopilot_act(&mut self, action: &BrainAction) -> bool {
        let BrainAction::Autopilot(act) = action else { return false };
        match act {
            AutopilotAct::Press(id) => {
                let at = self.place_of(action).map_or(FALLBACK, |r| (r.x, r.y + r.h + 4.0));
                self.app.autopilot_press(*id, at);
            }
            AutopilotAct::Confirm => self.app.autopilot_confirm(),
            AutopilotAct::Cancel => self.app.autopilot_cancel(),
            AutopilotAct::Card => {}
        }
        true
    }

    /// A press on `action` while the card is open: anything not its own leaves it.
    pub(super) fn autopilot_blur(&mut self, action: &BrainAction) {
        if self.app.autopilot_asking().is_some() && !matches!(action, BrainAction::Autopilot(_)) {
            self.app.autopilot_cancel();
        }
    }

    /// A key while the card is open: Esc leaves it; the card keeps every
    /// key, so nothing typed lands behind it. True when it took it.
    pub(super) fn autopilot_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if self.app.autopilot_asking().is_none() {
            return false;
        }
        if k.key == Key::Escape {
            self.app.autopilot_cancel();
            cx.redraw();
        }
        true
    }
}

/// What the autopilot's controls are to a screen reader or an agent.
pub(super) fn spec(app: &BrainApp, act: &AutopilotAct) -> Spec {
    match act {
        AutopilotAct::Press(id) => {
            let on = app.sessions.iter().any(|s| s.id == *id && s.autopilot);
            Spec::called(Role::Button, w::name()).selected(on).value(if on { w::tip_on() } else { w::tip_off() })
        }
        AutopilotAct::Confirm => Spec::called(Role::Button, w::turn_on()).value(w::ask()),
        AutopilotAct::Cancel => Spec::called(Role::Button, w::cancel()),
        // The card reads as one panel: its question.
        AutopilotAct::Card => Spec::called(Role::Group, w::ask()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click_on, draw, key, window};
    use super::super::Launch;
    use crate::ui::autopilot::AutopilotAct;
    use crate::ui::BrainAction;
    use nova_app::Key;
    use nova_brain::{Autonomy, Provider, Role, SessionInfo, State};
    use nova_paint::Prim;

    fn dispatcher() -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id: 12, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Auto, effort: None, profile: None, title: "Диспетчер".into(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Dispatcher, parent: None, voice_of: None, project: None, rest: true, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    fn says(prims: &[Prim], text: &str) -> bool {
        prims.iter().any(|p| matches!(p, Prim::Text { text: t, .. } if t.contains(text)))
    }

    #[test]
    fn the_button_asks_first_and_only_the_cards_button_turns_it_on() {
        let (mut w, f) = window("autopilot", &Launch::default());
        w.app.sessions = vec![dispatcher()];
        w.app.show_chat(12);
        let prims = draw(&mut w, &f);
        assert!(says(&prims, "Автопилот"), "the dispatcher's header has the button");
        let press = BrainAction::Autopilot(AutopilotAct::Press(12));
        click_on(&mut w, &press);
        assert!(w.app.autopilot_asking().is_some() && !w.app.sessions[0].autopilot, "the first press only asks");
        let prims = draw(&mut w, &f);
        for line in ["Включить Автопилот?", "команды вне песочницы", "записывается строкой", "За вами: этот переключатель"] {
            assert!(says(&prims, line), "{line}");
        }
        key(&mut w, Key::Char('x'), false);
        assert!(w.app.composer.draft.text().is_empty(), "nothing typed lands behind the card");
        key(&mut w, Key::Enter, false);
        assert!(w.app.autopilot_asking().is_some() && !w.app.sessions[0].autopilot, "Enter does not turn it on");
        key(&mut w, Key::Escape, false);
        assert!(w.app.autopilot_asking().is_none() && !w.app.sessions[0].autopilot, "Esc leaves it off");
        draw(&mut w, &f);
        click_on(&mut w, &press);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Autopilot(AutopilotAct::Card));
        assert!(w.app.autopilot_asking().is_some(), "a press on the card keeps it");
        click_on(&mut w, &BrainAction::Autopilot(AutopilotAct::Confirm));
        assert!(w.app.autopilot_asking().is_none());
        assert!(!w.app.sessions[0].autopilot, "the service's list lights it, not the press");
        // The service says it is on: one press asks to turn it off, no card.
        w.app.sessions[0].autopilot = true;
        draw(&mut w, &f);
        click_on(&mut w, &press);
        assert!(w.app.autopilot_asking().is_none());
    }

    #[test]
    fn a_chat_has_no_such_button() {
        let (mut w, f) = window("autopilot-chat", &Launch::default());
        let mut chat = dispatcher();
        (chat.role, chat.title) = (Role::Chat, "Сайт".into());
        w.app.sessions = vec![chat];
        w.app.show_chat(12);
        let prims = draw(&mut w, &f);
        assert!(!says(&prims, "Автопилот"));
        w.app.autopilot_press(12, (0.0, 0.0));
        assert!(w.app.autopilot_asking().is_none(), "nor a card");
    }
}
