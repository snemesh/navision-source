// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Отложить» in the window (`ui::snooze`): its menu opened at the item
//! or button pressed, a time chosen, «Вернуть сейчас», and «Своё время…»'s
//! field with its keys — Enter puts the chat away until the time typed,
//! Esc leaves it as it was, a press anywhere else too.

use super::{clip::Place, BrainWindow};
use crate::ui::snooze::SnoozeAct;
use crate::ui::BrainAction;
use nova_app::access::{Role, Spec};
use nova_app::{Cx, KeyEvent};
use nova_brain::project::Popup;
use nova_brain::words::snooze as w;
use nova_brain::BrainApp;

/// Where a menu opens whose control was not drawn (an agent's press).
const FALLBACK: (f32, f32) = (80.0, 80.0);
/// How long before a screen reader's look the menu may have been drawn, ms.
const DRAWN_AGO: i64 = 60_000;
/// A submenu's step right of its item, past the menu's own padding.
const SUBMENU_GAP: f32 = 10.0;

impl BrainWindow {
    /// A press of «Отложить»: true when it was one.
    pub(super) fn snooze_act(&mut self, action: &BrainAction) -> bool {
        let BrainAction::Snooze(act) = action else { return false };
        match act {
            SnoozeAct::Menu(id) => {
                let id = *id;
                self.snooze_menu(id, action);
            }
            SnoozeAct::Until(id, at) => self.app.snooze(*id, Some(*at)),
            SnoozeAct::Back(id) => self.app.snooze(*id, None),
            SnoozeAct::Custom(id) => {
                // The card takes the times' menu's place.
                let at = match self.app.projects.popup {
                    Some(Popup::Snooze { at, .. }) => at,
                    _ => self.place_of(action).map_or(FALLBACK, |r| (r.x, r.y)),
                };
                self.app.snooze_custom(*id, at);
            }
            SnoozeAct::Save => self.app.snooze_save(),
            SnoozeAct::Field => {}
        }
        true
    }

    /// The menu of times for chat `id`, by what was `pressed`: beside a
    /// chat menu's «Отложить», as its submenu; under a button.
    pub(super) fn snooze_menu(&mut self, id: u64, pressed: &BrainAction) {
        // The chat's menu stays open under its submenu.
        let menu = match self.app.projects.popup {
            Some(Popup::Chat { at, .. }) | Some(Popup::Snooze { menu: Some(at), .. }) => Some(at),
            _ => None,
        };
        let at = match self.place_of(pressed) {
            Some(r) if menu.is_some() => (r.x + r.w + SUBMENU_GAP, r.y - SUBMENU_GAP),
            Some(r) => (r.x, r.y + r.h + 4.0),
            None => FALLBACK,
        };
        self.app.projects.popup = Some(Popup::Snooze { id, at, menu });
    }

    /// Where the control of `action` was drawn last.
    pub(super) fn place_of(&self, action: &BrainAction) -> Option<nova_anim::RectF> {
        self.hits.iter().rev().find(|h| h.action == *action).map(|h| h.rect)
    }

    /// A press on `action` while a time is typed: anything but the field
    /// and its button leaves it.
    pub(super) fn snooze_blur(&mut self, action: &BrainAction) {
        if self.app.snoozing().is_some() && !matches!(action, BrainAction::Snooze(SnoozeAct::Field | SnoozeAct::Save)) {
            self.app.snooze_cancel();
        }
    }

    /// A key while a time is typed: true when it took it.
    pub(super) fn snooze_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if self.app.snoozing().is_none() {
            return false;
        }
        match nova_app::edit_key(k) {
            None => return true,
            Some((nova_brain::Key::Enter, _)) => self.app.snooze_save(),
            Some((nova_brain::Key::Escape, _)) => self.app.snooze_cancel(),
            Some((key, mods)) => {
                let effect = self.app.snooze_key(key, mods);
                self.clip(cx, Place::Snooze, effect);
            }
        }
        cx.redraw();
        true
    }

    /// Pasted or dictated text while a time is typed: true when it took it.
    pub(super) fn snooze_paste(&mut self, text: &str) -> bool {
        let Some(c) = self.app.sidebar.snoozing.as_mut() else { return false };
        c.draft.paste(&text.replace(['\n', '\r', '\t'], " "));
        true
    }
}

/// What «Отложить»'s controls are to a screen reader or an agent.
pub(super) fn spec(app: &BrainApp, act: &SnoozeAct) -> Spec {
    match act {
        // The header's «Вернётся …» of a snoozed chat opens the same menu.
        SnoozeAct::Menu(id) => match app.sessions.iter().find(|s| s.id == *id).and_then(|s| s.snoozed) {
            Some(until) => Spec::called(Role::Button, crate::ui::snooze::back_line(until)),
            None => Spec::called(Role::MenuItem, w::snooze()),
        },
        SnoozeAct::Until(_, at) => {
            let now = nova_brain::snooze::local_now();
            // The menu was drawn a moment ago: its «На 3 часа» is as of then.
            let label = nova_brain::snooze::choices(now).into_iter().find(|(_, t)| (nova_brain::snooze::to_ms(*t) - *at).abs() < DRAWN_AGO).map(|(l, _)| l);
            Spec::called(Role::MenuItem, label.unwrap_or_else(|| w::back_at(&nova_brain::snooze::when(nova_brain::snooze::local(*at), now))))
        }
        SnoozeAct::Custom(_) => Spec::called(Role::MenuItem, w::snooze_custom()),
        SnoozeAct::Back(_) => Spec::called(Role::MenuItem, w::unsnooze()),
        SnoozeAct::Field => {
            let typed = app.snoozing().map(|c| c.draft.text().to_string()).unwrap_or_default();
            Spec::called(Role::TextField, w::custom_title()).value(typed).focused(true)
        }
        SnoozeAct::Save => Spec::called(Role::Button, w::snooze()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{draw, key, window};
    use super::super::Launch;
    use super::*;
    use nova_app::{App, Key};

    #[test]
    fn a_rows_menu_opens_its_times_beside_its_snooze_item() {
        let (mut w, f) = window("snooze-beside", &Launch::default());
        let chat = |id: u64, title: &str| serde_json::from_str(&format!(r#"{{"id":{id},"provider":"claude","cwd":"/home/u/projects/site","state":"idle","title":"{title}","updated":{id}}}"#)).unwrap();
        w.app.sessions = vec![chat(1, "Сайт"), chat(2, "Диски"), chat(3, "Проверка клетки")];
        draw(&mut w, &f);
        let row = w.hits.iter().find(|h| h.action == BrainAction::Select(1)).map(|h| h.rect).expect("its row");
        let mut cx = Cx::default();
        App::event(&mut w, &mut cx, nova_app::Event::Press { pos: (row.x + 20.0, row.y + row.h / 2.0), button: nova_app::Button::Right, clicks: 1, mods: Default::default() });
        draw(&mut w, &f);
        let item = w.hits.iter().find(|h| h.action == BrainAction::Snooze(SnoozeAct::Menu(1))).map(|h| h.rect).expect("«Отложить» in its menu");
        super::super::tests::click_on(&mut w, &BrainAction::Snooze(SnoozeAct::Menu(1)));
        let prims = draw(&mut w, &f);
        let times: Vec<nova_anim::RectF> = w.hits.iter().filter(|h| matches!(h.action, BrainAction::Snooze(SnoozeAct::Until(1, _)))).map(|h| h.rect).collect();
        assert!(!times.is_empty(), "its times are open");
        assert!(times.iter().all(|t| t.x >= item.x + item.w), "beside the item, not over the chat's menu: {item:?} {times:?}");
        let menu_left = w.hits.iter().find(|h| h.action == BrainAction::Snooze(SnoozeAct::Menu(1))).map(|h| h.rect);
        assert_eq!(menu_left, Some(item), "the chat's menu stays open under its submenu, «Отложить» where it was");
        // Nothing of the sidebar under the menu is lit, nor named in it.
        let pointer = (times[0].x + 10.0, times[0].y + times[0].h / 2.0);
        App::event(&mut w, &mut cx, nova_app::Event::Motion { pos: pointer, mods: Default::default() });
        let prims_lit = draw(&mut w, &f);
        assert!(!prims_lit.iter().any(|p| matches!(p, nova_app::Prim::Plate { id, .. } if id.contains("side-lit"))), "no row lit under the menu");
        let names: Vec<String> = w.access(&prims).into_iter().filter(|n| n.role == Role::MenuItem).map(|n| n.label).collect();
        assert!(names.iter().all(|n| !n.contains("Проверка") && !n.contains("Диски") && !n.contains("Сайт")), "a menu item's name is its own words: {names:?}");
    }

    #[test]
    fn a_time_of_ones_own_is_typed_and_enter_puts_the_chat_away() {
        let (mut w, f) = window("snooze", &Launch::default());
        w.app.sessions = vec![serde_json::from_str(r#"{"id":3,"provider":"claude","cwd":"/p","state":"idle","title":"Диски"}"#).unwrap()];
        w.snooze_act(&BrainAction::Snooze(SnoozeAct::Custom(3)));
        assert!(w.app.snoozing().is_some(), "the field is open");
        for c in "2 ч".chars() {
            w.app.snooze_key(nova_brain::Key::Char(c), Default::default());
        }
        assert!(w.app.snooze_typed(nova_brain::snooze::local_now()).is_some(), "a time it takes");
        key(&mut w, Key::Enter, false);
        assert!(w.app.snoozing().is_none() && w.app.sessions[0].snoozed.is_some(), "away until then");
        w.app.current = Some(3);
        let prims = draw(&mut w, &f);
        let chip = w.access(&prims).into_iter().find(|n| n.label.starts_with("Вернётся "));
        assert!(chip.is_some(), "the open chat says it is snoozed and until when");
        w.snooze_act(&BrainAction::Snooze(SnoozeAct::Menu(3)));
        let prims = draw(&mut w, &f);
        assert!(w.access(&prims).iter().any(|n| n.label == w::unsnooze()), "its menu offers «Вернуть сейчас»");
        w.snooze_act(&BrainAction::Snooze(SnoozeAct::Back(3)));
        assert_eq!(w.app.sessions[0].snoozed, None, "«Вернуть сейчас»");
        w.snooze_act(&BrainAction::Snooze(SnoozeAct::Custom(3)));
        key(&mut w, Key::Escape, false);
        assert!(w.app.snoozing().is_none() && w.app.sessions[0].snoozed.is_none(), "Esc: nothing put away");
    }
}
