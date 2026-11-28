// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tray's menu opened from a pin ([`crate::top_bar::pins`]): the pin's lines of
//! NovaOS show at once, under the pin; the program's menu, when it has an
//! icon with one, is asked for and joins them below a separator when it comes.

use super::OpenMenu;
use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_core::OutputId;
use nova_tray::{wire::Request, Menu, MenuItem};

/// The id of the separator between NovaOS's lines and the program's.
const PARTING: i32 = i32::MIN;

/// `lines` of NovaOS, then the program's `menu`.
pub(super) fn joined(lines: &[MenuItem], menu: &Menu) -> Menu {
    let parting = MenuItem { id: PARTING, separator: true, ..Default::default() };
    let items = lines.iter().cloned().chain((!menu.items.is_empty()).then_some(parting)).chain(menu.items.iter().cloned()).collect();
    Menu { revision: menu.revision, items }
}

impl NovaState {
    /// Opens pin `pin`'s menu on `output`: `lines`, then the menu of tray
    /// icon `item` when there is one. Again on the same pin: closes it.
    pub(crate) fn tray_open_pin_menu(&mut self, pin: usize, item: Option<u64>, lines: Vec<MenuItem>, output: OutputId) {
        if let Some(open) = self.tray.menu.as_ref() {
            let same = open.pin.as_ref().is_some_and(|(p, _)| *p == pin);
            self.tray_close_open_menu();
            if same {
                return;
            }
        }
        let menu = Some(Menu { revision: 0, items: lines.clone() });
        self.tray.menu = Some(OpenMenu { item: item.unwrap_or(0), output, menu, open: Vec::new(), pin: Some((pin, lines)) });
        if let Some(id) = item {
            self.tray.link.send(&Request::OpenMenu { id });
        }
        self.frame.redraw(Redraw::Tray);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: i32, label: &str) -> MenuItem {
        MenuItem { id, label: label.into(), enabled: true, ..Default::default() }
    }

    #[test]
    fn the_programs_lines_come_after_a_separator() {
        let ours = [line(-1, "Перейти"), line(-3, "Открепить")];
        let theirs = Menu { revision: 4, items: vec![line(1, "Show App"), line(2, "Quit")] };
        let menu = joined(&ours, &theirs);
        assert_eq!(menu.items.iter().map(|i| i.id).collect::<Vec<_>>(), [-1, -3, PARTING, 1, 2]);
        assert!(menu.items[2].separator && menu.revision == 4);
        assert_eq!(joined(&ours, &Menu::default()).items.len(), 2, "no menu of the program: no separator");
    }
}
