// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The chips' menus in the window: they open and close, and pick the chat's
//! model, effort, permission mode and a new chat's folder
//! ([`nova_brain::BrainApp::pick_model`] and the like). Every row with a
//! flyout («Усилие ›») works as macOS's and Claude Code's: the pointer on
//! it or a press opens it (a second press does not close it); on its way
//! to the flyout the pointer may cross other rows (`menu_aim`); the arrows
//! walk the rows, the arrow toward the flyout opens it, the one away and
//! Esc come back, Enter picks.

use super::BrainWindow;
use crate::ui::{self, BrainAction, MenuSide};
use nova_anim::RectF;
use nova_app::{Cx, Key, KeyEvent};
use std::time::Instant;

/// What the pointer is over in an open menu.
enum Over {
    /// A row of the open flyout, by its order.
    Sub(usize),
    /// The open flyout, between its rows.
    Flyout,
    /// A row of the menu, by its order.
    Row(usize, BrainAction),
    /// Nothing to pick: a caption, a gap, beside the menu.
    Else,
}

impl BrainWindow {
    /// A press on the menu or its button. False when `action` is not the menu's.
    pub(super) fn menu_act(&mut self, action: &BrainAction) -> bool {
        let app = &mut self.app;
        match action {
            BrainAction::ModelMenu => app.toggle_menu(),
            BrainAction::ChipMenu(chip) => app.toggle_chip(*chip),
            BrainAction::Flyout(flyout) => {
                app.open_flyout(*flyout);
                app.menu.row = ui::menu_rows(app).iter().position(|a| a == action);
                self.menu_aim.clear();
            }
            BrainAction::PickRecent(folder) => app.pick_folder(folder.clone()),
            BrainAction::RemakeFolder => app.remake_folder(),
            BrainAction::TakeDesk => app.take_desk_back(),
            // The menu stays: its «Недавние» are now the host's.
            BrainAction::PickHost(host) => app.pick_host(host.as_deref()),
            // The choosers and «+»'s keys take the menu's place.
            BrainAction::PickFolder => {
                app.menu.open = false;
                self.choose_folder();
            }
            BrainAction::Attach => {
                app.menu.open = false;
                self.choose_files();
            }
            BrainAction::Begin(text) => {
                app.menu.open = false;
                app.insert(text);
                self.focus = super::Focus::Draft;
            }
            // A press inside the menu, on nothing it offers.
            BrainAction::Menu => {}
            BrainAction::CloseMenu => app.menu.open = false,
            BrainAction::PickModel(model) => app.pick_model(model.clone()),
            // A new chat on a subscription: with Settings' «Чаты» model of that CLI.
            BrainAction::Who(i) => {
                let settings = self.settings.text();
                self.app.pick_executor(i, |provider| nova_brain::settings::chat_model(settings, provider));
            }
            BrainAction::PickEffort(effort) => app.pick_effort(effort.clone()),
            BrainAction::PickAutonomy(autonomy) => app.pick_autonomy(*autonomy),
            // The menu stays open on what comes.
            BrainAction::RefreshLimits => app.refresh_limits(),
            _ => return false,
        }
        true
    }

    /// The pointer is over `action` at `at` (none: it left the window), at
    /// `now`: true when the open menu must be drawn anew — another row lit,
    /// a flyout opened or closed. On its way to an open flyout, inside the
    /// triangle of intent, the rows it crosses wait ([`super::menu_aim::GRACE`]). Nothing
    /// changes while the menus are shut.
    pub(super) fn menu_hover(&mut self, action: Option<&BrainAction>, at: Option<(f32, f32)>, now: Instant) -> bool {
        if !self.app.menu.open {
            self.menu_aim.clear();
            return false;
        }
        let was = self.menu_state();
        let Some(p) = at else {
            self.menu_aim.clear();
            if self.app.menu.flyout.is_none() {
                self.app.menu.row = None;
            }
            return self.menu_state() != was;
        };
        let (card, flyout, body) = self.menu_cards();
        let side = card.zip(body).map_or(MenuSide::Left, |(c, b)| ui::menu_side(c, b));
        match self.menu_over(action, p, flyout) {
            Over::Sub(k) => {
                self.menu_aim.clear();
                self.app.menu.sub_row = Some(k);
            }
            Over::Flyout => self.menu_aim.clear(),
            Over::Row(k, row) => {
                let open = self.app.menu.flyout.map(BrainAction::Flyout);
                if open.as_ref() == Some(&row) {
                    // On the row of the open flyout: the triangle starts here.
                    self.menu_aim.on_row(p);
                    self.app.menu.row = Some(k);
                    self.app.menu.sub_row = None;
                } else if !flyout.is_some_and(|f| self.menu_aim.hold(p, Some(row.clone()), f, side, now)) {
                    self.light(k, &row, Some(p));
                }
            }
            Over::Else => {
                if let Some(f) = flyout {
                    self.menu_aim.hold(p, None, f, side, now);
                } else {
                    self.app.menu.row = None;
                }
            }
        }
        self.menu_state() != was
    }

    /// The row the pointer rested on in the triangle takes the flyout's
    /// place once its [`super::menu_aim::GRACE`] is over; the window wakes for it then
    /// ([`BrainWindow::menu_due`]).
    pub(super) fn menu_settle(&mut self, now: Instant) {
        if let Some(row) = self.menu_aim.settle(now) {
            if let Some(k) = self.app.menu.open.then(|| ui::menu_rows(&self.app).iter().position(|a| *a == row)).flatten() {
                self.light(k, &row, None);
            }
        }
    }

    /// When a row waiting in the triangle takes over.
    pub(super) fn menu_due(&self) -> Option<Instant> {
        self.menu_aim.due()
    }

    /// The keys of an open menu: true when it took `k`.
    pub(super) fn menu_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if !self.app.menu.open {
            return false;
        }
        let side = match self.menu_cards() {
            (Some(c), _, Some(b)) => ui::menu_side(c, b),
            _ => MenuSide::Left,
        };
        let (toward, away) = match side {
            MenuSide::Left => (Key::Left, Key::Right),
            MenuSide::Right => (Key::Right, Key::Left),
        };
        let menu = &self.app.menu;
        let in_sub = menu.flyout.is_some() && menu.sub_row.is_some();
        match k.key {
            Key::Escape | Key::Left | Key::Right if k.key != toward && self.app.close_flyout() => {}
            Key::Escape => self.app.menu.open = false,
            Key::Up | Key::Down => {
                let down = k.key == Key::Down;
                if in_sub {
                    let n = ui::menu_flyout_rows(&self.app).len();
                    self.app.menu.sub_row = step(self.app.menu.sub_row, n, down);
                } else {
                    let rows = ui::menu_rows(&self.app);
                    if let Some(k) = step(self.app.menu.row, rows.len(), down) {
                        // The arrows light a row; only the arrow toward its flyout opens it.
                        self.app.menu.row = Some(k);
                        if self.app.menu.flyout.map(BrainAction::Flyout).as_ref() != Some(&rows[k]) {
                            self.app.close_flyout();
                        }
                    }
                }
            }
            key if key == toward && !in_sub => self.enter_flyout(),
            key if key == away => {}
            Key::Enter => {
                let picked = if in_sub {
                    self.app.menu.sub_row.and_then(|k| ui::menu_flyout_rows(&self.app).get(k).cloned())
                } else {
                    self.app.menu.row.and_then(|k| ui::menu_rows(&self.app).get(k).cloned())
                };
                match picked {
                    Some(BrainAction::Flyout(_)) => self.enter_flyout(),
                    Some(action) => {
                        self.menu_act(&action);
                    }
                    None => {}
                }
            }
            Key::Left | Key::Right => {}
            _ => return false,
        }
        self.menu_aim.clear();
        cx.redraw();
        true
    }

    /// The lit row opens its flyout, the keys on its first row.
    fn enter_flyout(&mut self) {
        let rows = ui::menu_rows(&self.app);
        if let Some(BrainAction::Flyout(f)) = self.app.menu.row.and_then(|k| rows.get(k)) {
            self.app.open_flyout(*f);
            self.app.menu.sub_row = (!ui::menu_flyout_rows(&self.app).is_empty()).then_some(0);
        }
    }

    /// Light the `k`-th row of the menu, `row`: a row with a flyout opens
    /// it (the triangle starts at `p`), any other closes the open one.
    fn light(&mut self, k: usize, row: &BrainAction, p: Option<(f32, f32)>) {
        let app = &mut self.app;
        app.menu.row = Some(k);
        match row {
            BrainAction::Flyout(f) => {
                app.open_flyout(*f);
                app.menu.sub_row = None;
                match p {
                    Some(p) => self.menu_aim.on_row(p),
                    None => self.menu_aim.clear(),
                }
            }
            _ => {
                app.close_flyout();
                self.menu_aim.clear();
            }
        }
    }

    fn menu_over(&self, action: Option<&BrainAction>, p: (f32, f32), flyout: Option<RectF>) -> Over {
        let Some(action) = action else { return Over::Else };
        if let Some(k) = ui::menu_flyout_rows(&self.app).iter().position(|a| a == action) {
            return Over::Sub(k);
        }
        if flyout.is_some_and(|f| f.contains(p)) {
            return Over::Flyout;
        }
        match ui::menu_rows(&self.app).iter().position(|a| a == action) {
            Some(k) => Over::Row(k, action.clone()),
            None => Over::Else,
        }
    }

    /// The open menu's card, its flyout's and the window under them, as
    /// last drawn (the menus' backgrounds, topmost first: the flyout's).
    fn menu_cards(&self) -> (Option<RectF>, Option<RectF>, Option<RectF>) {
        let mut cards = self.hits.iter().filter(|h| h.action == BrainAction::Menu).map(|h| h.rect);
        let body = self.hits.iter().find(|h| h.action == BrainAction::CloseMenu).map(|h| h.rect);
        let (first, second) = (cards.next(), cards.next());
        match (self.app.menu.flyout, second) {
            (Some(_), Some(card)) => (Some(card), first, body),
            _ => (first, None, body),
        }
    }

    fn menu_state(&self) -> (Option<usize>, Option<usize>, Option<nova_brain::models::Flyout>) {
        let m = &self.app.menu;
        (m.row, m.sub_row, m.flyout)
    }
}

/// The row after (`down`) or before `at` among `n`, kept at the ends as
/// macOS's; none lit yet: the first or the last.
fn step(at: Option<usize>, n: usize, down: bool) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match (at, down) {
        (None, true) => 0,
        (None, false) => n - 1,
        (Some(k), true) => (k + 1).min(n - 1),
        // A row lit past the end (the menu's rows changed under it) steps to the last one.
        (Some(k), false) => k.saturating_sub(1).min(n - 1),
    })
}


#[cfg(test)]
mod tests {
    use super::super::tests::{click_on, draw, key, window};
    use super::super::{Launch, BrainWindow};
    use crate::ui::{self, BrainAction, MenuSide};
    use nova_app::{prints::Frames, App, Key};
    use nova_brain::models::{Chip, Flyout, Model};
    use nova_brain::Provider;
    use std::sync::Arc;

    const EFFORT: BrainAction = BrainAction::Flyout(Flyout::Effort);

    /// A window with the model menu open, its models read.
    fn model_menu(name: &str) -> (BrainWindow, Frames) {
        let (mut w, mut f) = window(name, &Launch::default());
        w.app.menu.set_loader(Arc::new(|_| vec![Model { id: "gpt-5".into(), label: "GPT-5".into(), ..Default::default() }, Model { id: "gpt-5-mini".into(), label: "GPT-5 mini".into(), ..Default::default() }]));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ModelMenu);
        f.quiet(&mut w);
        assert!(w.app.menu.models(Provider::CODEX).is_some(), "the models are read");
        draw(&mut w, &f);
        (w, f)
    }

    /// The arrow toward the side the open menu's flyout goes.
    fn toward(w: &BrainWindow) -> Key {
        match w.menu_cards() {
            (Some(c), _, Some(b)) if ui::menu_side(c, b) == MenuSide::Right => Key::Right,
            _ => Key::Left,
        }
    }

    fn rect(w: &BrainWindow, action: &BrainAction) -> nova_anim::RectF {
        w.hits.iter().find(|h| h.action == *action).unwrap_or_else(|| panic!("{action:?} is drawn")).rect
    }

    /// Whether the motion itself redraws. Not through `event`: that also
    /// takes in what the window's workers answered meanwhile (the empty
    /// list, the pastes), which may come between two motions (#722).
    fn motion(w: &mut BrainWindow, pos: (f32, f32)) -> bool {
        w.pointer_moved(pos)
    }

    #[test]
    fn an_open_menu_sleeps_and_the_pointer_redraws_only_across_rows() {
        let (mut w, f) = window("menu-idle", &Launch::default());
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ChipMenu(Chip::Mode));
        draw(&mut w, &f);
        assert!(w.app.menu.open);
        assert_eq!((w.redraw_at(), w.animating()), (None, false), "open, it waits for the user");
        let row = w.hits.iter().find(|h| matches!(h.action, BrainAction::PickAutonomy(_))).unwrap().rect;
        assert!(motion(&mut w, (row.x + 4.0, row.y + 4.0)), "onto a row: it is lit");
        assert!(!motion(&mut w, (row.x + 8.0, row.y + 6.0)), "within the row: nothing to draw");
        click_on(&mut w, &BrainAction::CloseMenu);
        assert_eq!((w.redraw_at(), w.animating()), (None, false), "closed, still nothing wakes it");
    }

    #[test]
    fn a_press_on_a_flyouts_row_opens_it_and_a_second_keeps_it() {
        let (mut w, f) = model_menu("menu-press");
        let r = rect(&w, &EFFORT);
        // The pointer on the row opens it first, as it always reaches it.
        assert!(motion(&mut w, (r.x + 20.0, r.y + r.h / 2.0)));
        assert_eq!(w.app.menu.flyout, Some(Flyout::Effort));
        draw(&mut w, &f);
        click_on(&mut w, &EFFORT);
        assert_eq!(w.app.menu.flyout, Some(Flyout::Effort), "the press does not close what the pointer opened");
        draw(&mut w, &f);
        click_on(&mut w, &EFFORT);
        assert_eq!(w.app.menu.flyout, Some(Flyout::Effort), "nor a second press");
        assert!(w.hits.iter().any(|h| h.action == BrainAction::PickEffort(Some("low".into()))), "its levels are drawn");
    }

    #[test]
    fn a_diagonal_across_the_models_reaches_the_flyout_and_picks() {
        let (mut w, f) = model_menu("menu-aim");
        let r = rect(&w, &EFFORT);
        // From the value at the row's right, where the eye is.
        let from = (r.x + r.w - 40.0, r.y + r.h / 2.0);
        motion(&mut w, from);
        draw(&mut w, &f);
        let low = BrainAction::PickEffort(Some("low".into()));
        let to = rect(&w, &low);
        let to = (to.x + to.w / 2.0, to.y + to.h / 2.0);
        assert!(to.1 < rect(&w, &BrainAction::PickModel(Some("gpt-5".into()))).y, "the path crosses the models");
        let mut crossed = 0;
        for k in 1..=40 {
            let t = k as f32 / 40.0;
            let p = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            crossed += usize::from(matches!(w.hit(p), Some(BrainAction::PickModel(_))));
            motion(&mut w, p);
            draw(&mut w, &f);
            assert_eq!(w.app.menu.flyout, Some(Flyout::Effort), "step {k} at {p:?}: the flyout holds");
        }
        assert!(crossed > 0, "the way went over model rows");
        click_on(&mut w, &low);
        assert!(!w.app.menu.open, "picked: the menu closes");
        assert_eq!(w.app.chosen_effort().as_deref(), Some("low"), "the chat runs on it, as its chip says");
    }

    #[test]
    fn a_rest_on_a_model_on_the_way_gives_it_the_place() {
        let (mut w, f) = model_menu("menu-rest");
        let r = rect(&w, &EFFORT);
        motion(&mut w, (r.x + 40.0, r.y + r.h / 2.0));
        draw(&mut w, &f);
        let m = rect(&w, &BrainAction::PickModel(Some("gpt-5-mini".into())));
        let p = (r.x + 20.0, m.y + m.h / 2.0);
        assert!(super::super::menu_aim::aimed((r.x + 40.0, r.y + r.h / 2.0), p, w.menu_cards().1.unwrap(), crate::ui::MenuSide::Left), "the test's point is in the triangle");
        assert!(!motion(&mut w, p), "on the way: nothing changes yet");
        assert_eq!(w.app.menu.flyout, Some(Flyout::Effort));
        let due = w.redraw_at().expect("one wake, at the end of grace");
        w.menu_settle(due);
        assert_eq!(w.app.menu.flyout, None, "it rested: the model's row takes over");
        assert_eq!(w.redraw_at(), None, "and nothing more wakes it");
        // Straight up from «Усилие»: the row is meant, at once.
        motion(&mut w, (r.x + 40.0, r.y + r.h / 2.0));
        draw(&mut w, &f);
        assert!(motion(&mut w, (r.x + 40.0, m.y + m.h / 2.0)));
        assert_eq!(w.app.menu.flyout, None);
    }

    #[test]
    fn the_arrows_walk_the_rows_open_the_flyout_and_pick() {
        let (mut w, f) = model_menu("menu-keys");
        let rows = crate::ui::menu_rows(&w.app);
        let effort = rows.iter().position(|a| *a == EFFORT).unwrap();
        key(&mut w, Key::Up, false);
        assert_eq!(w.app.menu.row, Some(rows.len() - 1), "up from nothing: the last row");
        key(&mut w, Key::Down, false);
        assert_eq!(w.app.menu.row, Some(rows.len() - 1), "kept at the end");
        assert_eq!(w.app.menu.row, Some(effort), "«Усилие» is the last row");
        assert_eq!(w.app.menu.flyout, None, "lit by the keys, not opened");
        // The arrow toward the flyout's side opens it on its first row, the other comes back.
        let (to, back) = (toward(&w), if toward(&w) == Key::Left { Key::Right } else { Key::Left });
        key(&mut w, to, false);
        assert_eq!((w.app.menu.flyout, w.app.menu.sub_row), (Some(Flyout::Effort), Some(0)));
        draw(&mut w, &f);
        key(&mut w, back, false);
        assert_eq!((w.app.menu.flyout, w.app.menu.row), (None, Some(effort)), "back on «Усилие»");
        key(&mut w, Key::Enter, false);
        assert_eq!(w.app.menu.sub_row, Some(0), "Enter opens it too");
        key(&mut w, Key::Escape, false);
        assert!(w.app.menu.open && w.app.menu.flyout.is_none(), "Esc: the flyout first");
        let to = toward(&w);
        key(&mut w, to, false);
        key(&mut w, Key::Down, false);
        let low = crate::ui::menu_flyout_rows(&w.app)[1].clone();
        assert_eq!(low, BrainAction::PickEffort(Some("low".into())));
        key(&mut w, Key::Enter, false);
        assert!(!w.app.menu.open, "picked");
        assert_eq!(w.app.chosen_effort().as_deref(), Some("low"));
        key(&mut w, Key::Escape, false);
    }
}

#[cfg(test)]
mod review2_tests {
    /// Ревью-2: ↑ с подсвеченной строки, которой больше нет (ряды меню стали
    /// короче, пока оно открыто), даёт строку в пределах меню — иначе
    /// `rows[k]` в `menu_key` роняет окно.
    #[test]
    fn review2_up_from_a_row_past_the_end_stays_in_the_menu() {
        let n = 3;
        let k = super::step(Some(n + 2), n, false).expect("a row");
        assert!(k < n, "↑ from row {} of {n} lit row {k}", n + 2);
    }
}
