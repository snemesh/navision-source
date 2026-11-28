// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tray on the control socket: the programs in it, and what an agent
//! does to an icon — the same clicks and menu lines the user has, with the
//! same result on screen.

use crate::state::NovaState;
use nova_ipc::{Frame, Message, Request, TrayAct, TrayInfo};
use nova_tray::wire::{Orientation, Request as Tell};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::time::Duration;

/// What the service is told for an act that is only passed on: clicks and
/// the wheel, at `(x, y)`. `None`: the menu's acts, which the compositor
/// carries out itself.
fn tell(id: u64, action: &TrayAct, (x, y): (i32, i32)) -> Option<Tell> {
    Some(match *action {
        TrayAct::Activate => Tell::Activate { id, x, y },
        TrayAct::SecondaryActivate => Tell::SecondaryActivate { id, x, y },
        TrayAct::ContextMenu => Tell::ContextMenu { id, x, y },
        TrayAct::Scroll { delta, horizontal } => {
            let orientation = if horizontal { Orientation::Horizontal } else { Orientation::Vertical };
            Tell::Scroll { id, delta, orientation }
        }
        TrayAct::Menu | TrayAct::Pick { .. } | TrayAct::CloseMenu => return None,
    })
}

/// How long a menu request waits for the program: less than clients wait
/// for a reply (5 s).
const ANSWER: Duration = Duration::from_secs(4);

impl NovaState {
    /// [`Request::Tray`] and [`Request::TrayAction`]: the answer, or `None`
    /// when `client` hears later (a menu the program has yet to tell).
    pub(crate) fn ipc_tray(&mut self, client: u64, req: Request) -> Option<Message> {
        let error = |message: String| Some(Message::Error { message });
        let (id, action) = match req {
            Request::Tray => return Some(Message::Tray { items: self.tray_infos() }),
            Request::TrayAction { id, action } => (id, action),
            _ => return error("not a tray request".into()),
        };
        if !self.tray.link.running() {
            return error("служба трея nova-trayd не запущена".into());
        }
        let Some(item) = self.tray.link.item(id) else { return error(format!("в трее нет значка {id}")) };
        let has_menu = item.menu;
        let (x, y) = self.tray_at(id);
        if let Some(tell) = tell(id, &action, (x, y)) {
            if matches!(action, TrayAct::Activate | TrayAct::SecondaryActivate) {
                self.tray_hand_focus(id);
            }
            self.tray.link.send(&tell);
            if matches!(action, TrayAct::Activate) {
                self.tray_raise_later(id);
            }
            return Some(Message::Ok);
        }
        match action {
            TrayAct::Menu if !has_menu => return error(format!("у значка {id} нет меню NovaOS: его программа показывает своё (context_menu)")),
            TrayAct::Menu => return self.ipc_tray_menu(client, id),
            TrayAct::Pick { item: line } => {
                let shown = self.tray.menu.as_ref().filter(|m| m.item == id).and_then(|m| m.menu.as_ref()).is_some_and(|m| m.find(line).is_some());
                if shown {
                    self.tray_menu_item(line);
                } else {
                    self.tray_hand_focus(id);
                    self.tray.link.send(&Tell::MenuClicked { id, item: line });
                }
            }
            TrayAct::CloseMenu => self.tray_close_menu(id),
            // Passed on above.
            TrayAct::Activate | TrayAct::SecondaryActivate | TrayAct::ContextMenu | TrayAct::Scroll { .. } => {}
        }
        Some(Message::Ok)
    }

    /// Opens the menu of `id` on screen; its lines go to `client` once told.
    fn ipc_tray_menu(&mut self, client: u64, id: u64) -> Option<Message> {
        let open = self.tray.menu.as_ref().filter(|m| m.item == id);
        if let Some(menu) = open.and_then(|m| m.menu.clone()) {
            return Some(Message::TrayMenu { id, menu });
        }
        if open.is_none() {
            let output = self.tray_anchor(id).map_or(self.wm.desktop().active_output(), |(o, _, _)| o);
            self.tray_open_menu(id, output);
        }
        self.tray.menu_waiters.push((client, id));
        let timer = self.loop_handle.insert_source(Timer::from_duration(ANSWER), move |_, _, state| {
            if let Some(i) = state.tray.menu_waiters.iter().position(|w| *w == (client, id)) {
                state.tray.menu_waiters.remove(i);
                state.ipc_reply(client, Message::Error { message: format!("программа значка {id} не дала меню за {} с; меню, если придёт позже, откроется на экране", ANSWER.as_secs()) });
            }
            TimeoutAction::Drop
        });
        if let Err(err) = timer {
            tracing::warn!(error = %err.error, "tray: cannot time a menu's answer");
        }
        None
    }

    /// Every program in the tray, with where its icon is drawn.
    fn tray_infos(&self) -> Vec<TrayInfo> {
        self.tray
            .link
            .items()
            .iter()
            .map(|i| TrayInfo {
                id: i.id,
                app: i.app.clone(),
                title: i.title.clone(),
                tooltip: i.tooltip.clone(),
                status: i.status,
                menu: i.menu,
                frame: self.tray_anchor(i.id).map(|(_, _, r)| Frame { x: r.x, y: r.y, w: r.w, h: r.h }),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_and_the_wheel_are_passed_on_where_the_icon_is() {
        assert_eq!(tell(2, &TrayAct::Activate, (10, 20)), Some(Tell::Activate { id: 2, x: 10, y: 20 }));
        assert_eq!(tell(2, &TrayAct::SecondaryActivate, (1, 2)), Some(Tell::SecondaryActivate { id: 2, x: 1, y: 2 }));
        assert_eq!(tell(2, &TrayAct::ContextMenu, (1, 2)), Some(Tell::ContextMenu { id: 2, x: 1, y: 2 }));
        assert_eq!(tell(2, &TrayAct::Scroll { delta: -1, horizontal: true }, (0, 0)), Some(Tell::Scroll { id: 2, delta: -1, orientation: Orientation::Horizontal }));
        for menu in [TrayAct::Menu, TrayAct::Pick { item: 3 }, TrayAct::CloseMenu] {
            assert_eq!(tell(2, &menu, (0, 0)), None, "{menu:?} is the compositor's own");
        }
    }
}
