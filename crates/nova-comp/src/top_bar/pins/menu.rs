// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pin's menu (its right button): NovaOS's lines of the pin — go to its
//! window, move the pin left, unpin it — and, when the program of its open
//! window is in the tray with a menu, that menu after them (Claude's «Show
//! App», «Quit»). Drawn and run as the tray's menus are ([`crate::top_bar::tray`]);
//! NovaOS's lines have negative ids, the program's never do.

use crate::state::NovaState;
use nova_core::OutputId;
use nova_shell_ui::Action;
use nova_tray::MenuItem;

const GO: i32 = -1;
const LEFT: i32 = -2;
const UNPIN: i32 = -3;

/// NovaOS's lines of a pin on desktop `desk` (index); `live`: its window is
/// open; `first`: it is the leftmost.
fn lines(desk: usize, live: bool, first: bool) -> Vec<MenuItem> {
    let line = |id, label: String, enabled| MenuItem { id, label, enabled, ..Default::default() };
    let go = if live { format!("Перейти на стол {}", desk + 1) } else { format!("Открыть на столе {}", desk + 1) };
    vec![line(GO, go, true), line(LEFT, "Сдвинуть левее".into(), !first), line(UNPIN, "Открепить".into(), true)]
}

impl NovaState {
    /// A press of another button than the left one on pin `i`: the right
    /// one opens its menu.
    pub(crate) fn pin_button(&mut self, i: usize, button: u32) {
        if button != crate::input::BTN_RIGHT {
            return;
        }
        let Some(view) = self.pins_view().into_iter().nth(i) else { return };
        let window = self.pins.book.window(i).filter(|&id| self.wm.desktop().window(id).is_some());
        let item = window.and_then(|id| self.window_pid(id)).and_then(|pid| self.tray.item_of(pid));
        let output = self.pin_output(i);
        self.tray_open_pin_menu(i, item, lines(view.desk, view.live, i == 0), output);
    }

    /// A line of NovaOS in pin `i`'s menu was clicked (the menu is closed).
    pub(crate) fn pin_menu_pick(&mut self, i: usize, line: i32) {
        match line {
            GO => self.pin_go(i),
            LEFT => self.pin_left(i),
            UNPIN => self.unpin(i),
            _ => {}
        }
    }

    /// The output pin `i` is drawn on: the active one if it is drawn there.
    fn pin_output(&self, i: usize) -> OutputId {
        let active = self.wm.desktop().active_output();
        let drawn = |o: &OutputId| self.shell.scene(*o).is_some_and(|s| s.hits.iter().any(|h| h.action == Action::Pin(i)));
        if drawn(&active) {
            return active;
        }
        self.wm.heads().iter().map(|h| h.id).find(drawn).unwrap_or(active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_say_where_and_what_can_be_done() {
        let open = lines(2, true, false);
        assert_eq!(open.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(), ["Перейти на стол 3", "Сдвинуть левее", "Открепить"]);
        assert!(open.iter().all(|l| l.id < 0 && l.enabled), "NovaOS's ids are negative");
        let first = lines(0, false, true);
        assert_eq!(first[0].label, "Открыть на столе 1", "a closed window's program starts there");
        assert!(!first[1].enabled, "the leftmost cannot go further");
    }
}
