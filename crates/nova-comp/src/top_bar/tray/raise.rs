// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A left click on a tray icon brings its program's window, on whatever
//! desktop it is. The program raises it itself when it can (the token of
//! [`NovaState::tray_hand_focus`]); one that only shows its window where it
//! is (Electron: Claude Desktop) or only asks the X server to activate it
//! (Wine: Battle.net, whose window stayed under the others) gets it raised by
//! NovaOS a moment later.

use crate::state::NovaState;
use nova_core::WindowId;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::time::{Duration, Instant};

/// How long the program has to raise its window itself after the click: a
/// D-Bus call and a Wayland round trip take a few milliseconds; longer, and
/// the click looks ignored.
const OWN_RAISE: Duration = Duration::from_millis(350);

/// The window of the clicked program to show: none when one of its windows
/// has the focus (the program showed what it wanted), else its top window
/// on the desktop shown, else its top one elsewhere. `mine` is the
/// program's windows with their desktops, bottom to top.
fn to_raise(focused_mine: bool, shown: usize, mine: &[(WindowId, usize)]) -> Option<WindowId> {
    if focused_mine {
        return None;
    }
    let here = mine.iter().rev().find(|&&(_, ws)| ws == shown);
    here.or(mine.last()).map(|&(id, _)| id)
}

impl NovaState {
    /// After a left click on icon `id`: the program's window is shown if
    /// the program has not raised it by itself in [`OWN_RAISE`].
    pub(super) fn tray_raise_later(&mut self, id: u64) {
        let Some((pid, at)) = self.tray.clicked else { return };
        if self.tray.link.item(id).and_then(|i| i.pid) != Some(pid) {
            return;
        }
        let timer = Timer::from_duration(OWN_RAISE);
        if let Err(err) = self.loop_handle.insert_source(timer, move |_, _, state| {
            state.tray_raise(pid, at);
            TimeoutAction::Drop
        }) {
            tracing::warn!(error = %err.error, "tray: cannot wait for the program's window");
        }
    }

    fn tray_raise(&mut self, pid: u32, at: Instant) {
        // A newer click decides.
        if self.tray.clicked != Some((pid, at)) {
            return;
        }
        let desktop = self.wm.desktop();
        let focused_mine = desktop.focused().is_some_and(|w| self.window_pid(w) == Some(pid));
        let mine: Vec<(WindowId, usize)> = desktop
            .all_windows()
            .filter(|&w| self.window_pid(w) == Some(pid))
            .filter_map(|w| desktop.window(w).map(|win| (w, win.workspace)))
            .collect();
        let Some(window) = to_raise(focused_mine, desktop.active_workspace(), &mine) else { return };
        tracing::info!(pid, ?window, "tray: the program left its window unfocused, showing it");
        self.activate_window(window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_the_program_left_unfocused_is_raised() {
        let (a, b, c) = (WindowId(1), WindowId(2), WindowId(3));
        assert_eq!(to_raise(false, 2, &[(a, 0), (b, 1)]), Some(b), "the top one elsewhere");
        assert_eq!(to_raise(true, 2, &[(a, 0)]), None, "the program raised it itself");
        assert_eq!(to_raise(false, 0, &[(a, 0), (b, 1)]), Some(a), "its window here, under others (Battle.net)");
        assert_eq!(to_raise(false, 0, &[(a, 0), (b, 1), (c, 0)]), Some(c), "the top one here");
        assert_eq!(to_raise(false, 0, &[]), None, "no window at all: it opens one by itself");
    }
}
