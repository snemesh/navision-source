// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's password windows stay in front of what opens after them: the
//! polkit agent's and the keyring prompter's (`nova-polkit-agent`,
//! `nova-keyring-prompter`, both with the app id [`APP_ID`]). The keyring
//! asks for its password while the session is still starting, and the
//! windows that come back after a restart (terminals, Claude) would cover
//! the dialog and take the keyboard (seen 2026-10-27). So when any window
//! gets its app id and a password window is on the screen, the newest one
//! of them gets the keyboard and the top again.
//!
//! Only windows on the screen count: a password window on another desktop
//! does not pull the user there when something opens here. A click into
//! another window still raises that one: the dialog is in front of what
//! opens, not glued on top.

use crate::state::NovaState;
use nova_core::{Command, Desktop, WindowId};

/// The app id of NovaOS's password windows.
pub const APP_ID: &str = "nova-polkit-agent";

/// The password window that should have the keyboard, if any: the newest
/// one on the screen, unless it has it already.
fn wants_focus(windows: impl Iterator<Item = (WindowId, bool, bool)>, focused: Option<WindowId>) -> Option<WindowId> {
    let newest = windows.filter(|&(_, password, shown)| password && shown).map(|(id, ..)| id).max()?;
    (focused != Some(newest)).then_some(newest)
}

/// Whether window `id` is on a workspace its output shows.
fn shown(d: &Desktop, id: WindowId) -> bool {
    d.window(id).is_some_and(|w| d.output(w.output).is_some_and(|o| o.active_workspace() == w.workspace))
}

impl NovaState {
    /// A window got its app id: a password window on the screen keeps the
    /// keyboard and the top.
    pub fn password_window_in_front(&mut self) {
        let d = self.wm.desktop();
        let windows = d.all_windows().map(|id| (id, self.wm.app_id(id) == APP_ID, shown(d, id)));
        if let Some(id) = wants_focus(windows, d.focused()) {
            tracing::debug!(?id, "a password window comes back in front");
            self.exec(Command::Focus(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_shown_password_window_takes_the_keyboard() {
        let (term, pw, pw2) = (WindowId(1), WindowId(2), WindowId(3));
        let all = || [(term, false, true), (pw, true, true), (pw2, true, true)].into_iter();
        assert_eq!(wants_focus(all(), Some(term)), Some(pw2));
        assert_eq!(wants_focus(all(), Some(pw2)), None, "it has it already");
    }

    #[test]
    fn nothing_moves_without_a_password_window_on_the_screen() {
        let (term, pw) = (WindowId(1), WindowId(2));
        assert_eq!(wants_focus([(term, false, true)].into_iter(), Some(term)), None);
        assert_eq!(wants_focus([(term, false, true), (pw, true, false)].into_iter(), Some(term)), None, "another desktop's stays there");
    }
}
