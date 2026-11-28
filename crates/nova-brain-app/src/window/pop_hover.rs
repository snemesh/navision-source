// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pointer over an open menu of the sidebar (a chat's, a group's,
//! «Отложить»'s times): the row under it lights, and resting on a chat
//! menu's «Отложить» opens the times beside it, as macOS's submenus do. On
//! its way to them the pointer may cross other rows of the chat's menu
//! (`menu_aim`); a row it stops on closes the times (#887).

use super::menu_aim::Aim;
use super::{under, BrainWindow};
use crate::ui::snooze::SnoozeAct;
use crate::ui::{BrainAction, MenuSide, ProjectAction};
use nova_anim::RectF;
use nova_brain::project::Popup;
use std::time::Instant;

#[derive(Debug, Default)]
pub(super) struct PopHover {
    /// The row lit under the pointer, as last drawn.
    lit: Option<RectF>,
    /// The way from «Отложить» to its open times.
    aim: Aim<BrainAction>,
}

/// A menu's card or the backdrop round it: no row.
fn is_cover(action: &BrainAction) -> bool {
    matches!(action, BrainAction::Project(ProjectAction::Popup | ProjectAction::ClosePopup))
}

impl BrainWindow {
    /// The pointer moved to `at` (none: it left the window): true when the
    /// menu looks different — another row lit, the times opened or closed.
    pub(super) fn pop_hover(&mut self, at: Option<(f32, f32)>, now: Instant) -> bool {
        let Some(popup) = self.app.projects.popup.clone() else {
            self.pop.aim.clear();
            return self.pop.lit.take().is_some();
        };
        let over = at.and_then(|p| under(&self.hits, p)).filter(|h| !is_cover(&h.action)).map(|h| (h.rect, h.action.clone()));
        let lit = over.as_ref().map(|(r, _)| *r);
        let mut changed = lit != self.pop.lit;
        self.pop.lit = lit;
        let (Some(p), Popup::Chat { id, .. } | Popup::Snooze { id, menu: Some(_), .. }) = (at, &popup) else { return changed };
        let row = BrainAction::Snooze(SnoozeAct::Menu(*id));
        let open = matches!(popup, Popup::Snooze { .. });
        let action = over.map(|(_, a)| a);
        if action.as_ref() == Some(&row) {
            if !open {
                self.snooze_menu(*id, &row);
                changed = true;
            }
            self.pop.aim.on_row(p);
            return changed;
        }
        // The times are the topmost card.
        let card = || self.hits.iter().find(|h| h.action == BrainAction::Project(ProjectAction::Popup)).map(|h| h.rect);
        let Some(times) = open.then(card).flatten() else { return changed };
        if times.contains(p) {
            self.pop.aim.clear();
            return changed;
        }
        let side = if times.x >= p.0 { MenuSide::Right } else { MenuSide::Left };
        let another = action.is_some();
        if !self.pop.aim.hold(p, action, times, side, now) && another {
            self.close_times();
            changed = true;
        }
        changed
    }

    /// A row the pointer stopped on in the triangle takes over: the times close.
    pub(super) fn pop_settle(&mut self, now: Instant) {
        if self.pop.aim.settle(now).is_some() {
            self.close_times();
        }
    }

    /// When a row waiting in the triangle takes over.
    pub(super) fn pop_due(&self) -> Option<Instant> {
        self.pop.aim.due()
    }

    /// «Отложить»'s times close; the chat's menu they opened from stays.
    fn close_times(&mut self) {
        if let Some(Popup::Snooze { id, menu: Some(at), .. }) = self.app.projects.popup {
            self.app.projects.popup = Some(Popup::Chat { id, at });
        }
        self.pop.aim.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{draw, window};
    use super::super::Launch;
    use super::*;
    use nova_app::{App, Button, Cx, Event, Prim};

    fn moved(w: &mut BrainWindow, pos: (f32, f32)) {
        App::event(w, &mut Cx::default(), Event::Motion { pos, mods: Default::default() });
    }

    fn rect(w: &BrainWindow, action: &BrainAction) -> RectF {
        w.hits.iter().find(|h| h.action == *action).map(|h| h.rect).unwrap_or_else(|| panic!("{action:?} is drawn"))
    }

    fn lit(prims: &[Prim]) -> Vec<RectF> {
        prims.iter().filter_map(|p| match p { Prim::Plate { id, rect, .. } if id.contains("pj-menu-open") => Some(*rect), _ => None }).collect()
    }

    #[test]
    fn the_row_under_the_pointer_lights_and_snooze_opens_its_times_on_hover() {
        let (mut w, f) = window("pop-hover", &Launch::default());
        let chat = |id: u64, title: &str| serde_json::from_str(&format!(r#"{{"id":{id},"provider":"claude","cwd":"/home/u/projects/site","state":"idle","title":"{title}","updated":{id}}}"#)).unwrap();
        w.app.sessions = vec![chat(1, "Сайт"), chat(2, "Диски")];
        draw(&mut w, &f);
        let row = rect(&w, &BrainAction::Select(1));
        App::event(&mut w, &mut Cx::default(), Event::Press { pos: (row.x + 20.0, row.y + row.h / 2.0), button: Button::Right, clicks: 1, mods: Default::default() });
        draw(&mut w, &f);
        let snooze = BrainAction::Snooze(SnoozeAct::Menu(1));
        let copy = rect(&w, &BrainAction::Chat(crate::ui::chat_menu::ChatAct::CopyPath(1)));
        moved(&mut w, (copy.x + 20.0, copy.y + copy.h / 2.0));
        let prims = draw(&mut w, &f);
        assert_eq!(lit(&prims), [copy], "the row under the pointer is lit");
        let item = rect(&w, &snooze);
        moved(&mut w, (item.x + 20.0, item.y + item.h / 2.0));
        assert!(matches!(w.app.projects.popup, Some(Popup::Snooze { id: 1, menu: Some(_), .. })), "resting on «Отложить» opens its times");
        draw(&mut w, &f);
        let three = w.hits.iter().find(|h| matches!(h.action, BrainAction::Snooze(SnoozeAct::Until(1, _)))).map(|h| h.rect).expect("its times");
        // On the way there, across the chat menu's next row: the times stay.
        let below = (item.x + item.w - 4.0, item.y + item.h + 15.0);
        moved(&mut w, below);
        assert!(matches!(w.app.projects.popup, Some(Popup::Snooze { .. })), "heading for the times, the row below waits");
        moved(&mut w, (three.x + 20.0, three.y + three.h / 2.0));
        let prims = draw(&mut w, &f);
        assert!(lit(&prims).contains(&three), "a time under the pointer is lit: {:?}", lit(&prims));
        // Straight to another row of the chat's menu: the times close.
        moved(&mut w, (copy.x + 20.0, copy.y + copy.h / 2.0));
        assert!(matches!(w.app.projects.popup, Some(Popup::Chat { id: 1, .. })), "another row closes the times, the menu stays");
    }
}
