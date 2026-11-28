// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the pointer does to the tray: a left click activates the program
//! (or opens the menu of an icon that is only a menu), the right button
//! opens its menu (or the program's own, when NovaOS has none to draw),
//! the middle one is the secondary activation, the wheel scrolls it. In the
//! open menu a line with a submenu opens it — also when the pointer comes
//! to rest on it, as on macOS — and any other line is clicked and closes
//! the menu.

use crate::frame::clock::Redraw;
use crate::{input::BTN_RIGHT, windows::layers::UnderRef, state::NovaState};
use nova_core::OutputId;
use nova_shell_ui::{Action, Hit};
use nova_tray::{wire::{Orientation, Request}, Menu};
use smithay::utils::{Logical, Point};

const BTN_MIDDLE: u32 = 0x112;
/// The wheel's travel that makes one step (a notch: v120 of 120 is 15).
const STEP: f64 = 15.0;

/// Which column of `menu`, with `open` opened, holds line `item`.
fn depth_of(menu: &Menu, open: &[i32], item: i32) -> Option<usize> {
    menu.columns(open).iter().position(|column| column.iter().any(|i| i.id == item))
}

/// Whole wheel steps in `travel`, and what is left of it.
fn steps(travel: f64) -> (i32, f64) {
    let whole = (travel / STEP).trunc();
    (whole as i32, travel - whole * STEP)
}

impl NovaState {
    /// The middle of icon `id` on the desktop, logical pixels, and its
    /// output: on the active output if it is drawn there.
    pub(crate) fn tray_anchor(&self, id: u64) -> Option<(OutputId, (i32, i32), nova_anim::RectF)> {
        let active = self.wm.desktop().active_output();
        let mut found = None;
        for (output, scene) in self.shell.scenes() {
            let Some(hit) = scene.hits.iter().find(|h| h.action == Action::Tray(id)) else { continue };
            let s = self.wm.screen(*output);
            let rect = nova_anim::RectF::new(hit.rect.x + s.x, hit.rect.y + s.y, hit.rect.w, hit.rect.h);
            let at = ((rect.x + rect.w / 2.0) as i32, (rect.y + rect.h / 2.0) as i32);
            if *output == active || found.is_none() {
                found = Some((*output, at, rect));
            }
        }
        found
    }

    /// Where a request about icon `id` says it is: the middle of its bottom
    /// edge (a program puts its menu's corner there, below the bar), or the
    /// pointer when it is not drawn — in the program's own coordinates (X's
    /// pixels for an X11 app: Wine puts its menu there).
    pub(super) fn tray_at(&self, id: u64) -> (i32, i32) {
        let at = self.tray_anchor(id).map_or((self.input.pointer_pos().x as i32, self.input.pointer_pos().y as i32), |(_, (x, _), rect)| {
            (x, (rect.y + rect.h).ceil() as i32)
        });
        self.point_for_program(self.tray.link.item(id).and_then(|i| i.pid), at)
    }

    /// Asks the program of icon `id` to show its own menu.
    pub(super) fn tray_context_menu(&mut self, id: u64) {
        let (x, y) = self.tray_at(id);
        self.tray.link.send(&Request::ContextMenu { id, x, y });
    }

    /// A left click on icon `id`.
    pub(crate) fn tray_click(&mut self, id: u64) {
        let Some(item) = self.tray.link.item(id) else { return };
        if item.only_menu && item.menu {
            let output = self.tray_anchor(id).map_or(self.wm.desktop().active_output(), |(o, _, _)| o);
            self.tray_open_menu(id, output);
            return;
        }
        // Before the click is noted: whether it is the second of a double click.
        let last = item.pid.and_then(|pid| self.tray.clicked.filter(|&(p, _)| p == pid)).map(|(_, at)| at);
        let times = super::activation::activations(&item.app, last, std::time::Instant::now());
        self.tray_hand_focus(id);
        let (x, y) = self.tray_at(id);
        for _ in 0..times {
            self.tray.link.send(&Request::Activate { id, x, y });
        }
        self.tray_raise_later(id);
    }

    /// The user clicked icon `id`: the window its program raises now is
    /// focused, and its desktop shown, as for an app started from the dock.
    /// Programs that take a token (SNI `ProvideXdgActivationToken`: Qt,
    /// KDE) get one; the others' own requests count for a moment.
    pub(super) fn tray_hand_focus(&mut self, id: u64) {
        let token = self.protocols.click_token();
        self.tray.link.send(&Request::ProvideToken { id, token });
        self.tray.clicked = self.tray.link.item(id).and_then(|i| i.pid).map(|pid| (pid, std::time::Instant::now()));
    }

    /// A press of another button than the left one on the shell's `action`.
    pub(crate) fn tray_button(&mut self, action: &Action, button: u32) {
        if let Action::Pin(i) = *action {
            return self.pin_button(i, button);
        }
        // Outside the open menu: the menu's backdrop is over the icons. On
        // another icon its menu opens instead; on the menu's own it closes.
        if *action == Action::CloseTrayMenu {
            return match self.icon_under_menu(self.input.pointer_pos()).filter(|_| button == BTN_RIGHT) {
                Some(icon) => self.tray_button(&icon, button),
                None => self.tray_close_open_menu(),
            };
        }
        let Action::Tray(id) = *action else { return };
        match button {
            BTN_RIGHT => {
                let output = self.tray_anchor(id).map_or(self.wm.desktop().active_output(), |(o, _, _)| o);
                self.tray_open_menu(id, output);
            }
            BTN_MIDDLE => {
                self.tray_hand_focus(id);
                let (x, y) = self.tray_at(id);
                self.tray.link.send(&Request::SecondaryActivate { id, x, y });
            }
            _ => {}
        }
    }

    /// The tray icon or pin at `pos` under the open menu's backdrop.
    fn icon_under_menu(&self, pos: Point<f64, Logical>) -> Option<Action> {
        let head = self.wm.head_at(pos)?;
        let scene = self.shell.scene(head.id)?;
        let s = self.wm.screen(head.id);
        let mut under = scene.hits_under(pos.x as f32 - s.x, pos.y as f32 - s.y).map(|h| &h.action);
        under.find(|a| !matches!(a, Action::CloseTrayMenu | Action::Layers(_))).filter(|a| matches!(a, Action::Pin(_) | Action::Tray(_))).cloned()
    }

    /// The wheel moved by (`dx`, `dy`) over the pointer: scrolls a tray
    /// icon under it, by whole notches. True when it was over one.
    pub(crate) fn tray_wheel(&mut self, dx: f64, dy: f64) -> bool {
        let UnderRef::Shell(_, &Hit { action: Action::Tray(id), .. }) = self.under_ref(self.input.pointer_pos()) else {
            self.tray.wheel = (0, 0.0, 0.0);
            return false;
        };
        if self.tray.wheel.0 != id {
            self.tray.wheel = (id, 0.0, 0.0);
        }
        let (sx, rx) = steps(self.tray.wheel.1 + dx);
        let (sy, ry) = steps(self.tray.wheel.2 + dy);
        self.tray.wheel = (id, rx, ry);
        for (delta, orientation) in [(sy, Orientation::Vertical), (sx, Orientation::Horizontal)] {
            if delta != 0 {
                self.tray.link.send(&Request::Scroll { id, delta, orientation });
            }
        }
        true
    }

    /// Opens the menu of icon `id` on `output`: NovaOS's, or the program's
    /// own when it has none to draw. Again on the icon of the open menu: closes it.
    pub(crate) fn tray_open_menu(&mut self, id: u64, output: OutputId) {
        let Some(item) = self.tray.link.item(id) else { return };
        let has_menu = item.menu;
        if let Some((open, pinned)) = self.tray.menu.as_ref().map(|m| (m.item, m.pin.is_some())) {
            self.tray_close_menu(open);
            if open == id && !pinned {
                return;
            }
        }
        if !has_menu {
            self.tray_context_menu(id);
            return;
        }
        self.tray.menu = Some(super::OpenMenu { item: id, output, menu: None, open: Vec::new(), pin: None });
        self.tray.link.send(&Request::OpenMenu { id });
        self.frame.redraw(Redraw::Tray);
    }

    /// Closes the menu of icon `id`, if it is the one open.
    pub(crate) fn tray_close_menu(&mut self, id: u64) {
        if self.tray.menu.as_ref().is_some_and(|m| m.item == id) {
            self.tray.menu = None;
            if id != 0 {
                self.tray.link.send(&Request::CloseMenu { id });
            }
            self.frame.redraw(Redraw::Tray);
        }
    }

    /// Closes the menu that is open (a click beside it, Esc).
    pub(crate) fn tray_close_open_menu(&mut self) {
        if let Some(id) = self.tray.menu.as_ref().map(|m| m.item) {
            self.tray_close_menu(id);
        }
    }

    /// A click on line `line` of the open menu.
    pub(crate) fn tray_menu_item(&mut self, line: i32) {
        let Some(open) = self.tray.menu.as_ref() else { return };
        let id = open.item;
        if let Some(pin) = open.pin.as_ref().map(|(i, _)| *i).filter(|_| line < 0) {
            self.tray_close_menu(id);
            self.pin_menu_pick(pin, line);
            return;
        }
        let Some(menu) = open.menu.as_ref() else { return };
        let Some(item) = menu.find(line) else { return };
        if item.opens() {
            self.tray_open_submenu(line);
            return;
        }
        if item.clickable() {
            // «Открыть», «Показать окно»: the same as a click on the icon.
            self.tray_hand_focus(id);
            self.tray.link.send(&Request::MenuClicked { id, item: line });
        }
        self.tray_close_menu(id);
    }

    /// Opens the submenu of line `line`, closing those of its column's other lines.
    fn tray_open_submenu(&mut self, line: i32) {
        let Some(open) = self.tray.menu.as_mut() else { return };
        let Some(menu) = open.menu.as_ref() else { return };
        let Some(depth) = depth_of(menu, &open.open, line) else { return };
        if open.open.get(depth) == Some(&line) {
            return;
        }
        open.open.truncate(depth);
        open.open.push(line);
        let id = open.item;
        self.tray.link.send(&Request::OpenSubmenu { id, item: line });
        self.frame.redraw(Redraw::Tray);
    }

    /// The pointer came to rest on another shell button: over a line of the
    /// open menu, its submenu opens, and those of deeper columns close.
    pub(crate) fn tray_hover(&mut self, action: Option<&Action>) {
        let Some(&Action::TrayMenuItem(line)) = action else { return };
        let Some(open) = self.tray.menu.as_mut() else { return };
        let Some(menu) = open.menu.as_ref() else { return };
        let Some(item) = menu.find(line) else { return };
        if item.opens() {
            self.tray_open_submenu(line);
            return;
        }
        if let Some(depth) = depth_of(menu, &open.open, line).filter(|d| open.open.len() > *d) {
            open.open.truncate(depth);
            self.frame.redraw(Redraw::Tray);
        }
    }

    /// The program told its menu (opened, or changed while open).
    pub(super) fn tray_menu_came(&mut self, id: u64, menu: Menu) {
        if let Some(open) = self.tray.menu.as_mut().filter(|m| m.item == id) {
            let shown = match &open.pin {
                Some((_, lines)) => super::pin_menu::joined(lines, &menu),
                None => menu.clone(),
            };
            let depth = shown.open_depth(&open.open);
            open.open.truncate(depth);
            open.menu = Some(shown);
            self.frame.redraw(Redraw::Tray);
        }
        let (waiting, rest): (Vec<_>, Vec<_>) = self.tray.menu_waiters.drain(..).partition(|(_, i)| *i == id);
        self.tray.menu_waiters = rest;
        for (client, _) in waiting {
            self.ipc_reply(client, nova_ipc::Message::TrayMenu { id, menu: menu.clone() });
        }
    }

    /// The menu could not be read: the program shows its own, if it can.
    pub(super) fn tray_menu_failed(&mut self, id: u64, error: String) {
        tracing::warn!(id, %error, "tray: no menu");
        if self.tray.menu.as_ref().is_some_and(|m| m.item == id && m.menu.is_none()) {
            self.tray.menu = None;
            self.frame.redraw(Redraw::Tray);
            self.tray_context_menu(id);
        }
        let (waiting, rest): (Vec<_>, Vec<_>) = self.tray.menu_waiters.drain(..).partition(|(_, i)| *i == id);
        self.tray.menu_waiters = rest;
        for (client, _) in waiting {
            self.ipc_reply(client, nova_ipc::Message::Error { message: format!("меню не прочитать: {error}") });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_tray::MenuItem;

    fn menu() -> Menu {
        let line = |id, label: &str| MenuItem { id, label: label.into(), enabled: true, ..Default::default() };
        let inner = MenuItem { submenu: true, children: vec![line(6, "Дно")], ..line(5, "Глубже") };
        let more = MenuItem { submenu: true, children: vec![inner, line(7, "Рядом")], ..line(4, "Ещё") };
        Menu { revision: 1, items: vec![line(1, "Открыть"), more, line(8, "Выход")] }
    }

    #[test]
    fn a_line_is_found_in_its_column() {
        let m = menu();
        assert_eq!(depth_of(&m, &[], 1), Some(0));
        assert_eq!(depth_of(&m, &[], 7), None, "a closed submenu's lines are not shown");
        assert_eq!(depth_of(&m, &[4], 7), Some(1));
        assert_eq!(depth_of(&m, &[4, 5], 6), Some(2));
        assert_eq!(depth_of(&m, &[4, 5], 8), Some(0));
    }

    #[test]
    fn the_wheel_steps_by_notches_and_keeps_the_rest() {
        assert_eq!(steps(15.0), (1, 0.0));
        assert_eq!(steps(-31.0), (-2, -1.0));
        let (s, rest) = steps(10.0);
        assert_eq!(s, 0);
        assert_eq!(steps(rest + 10.0).0, 1, "two half notches make a step");
    }
}
