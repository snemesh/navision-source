// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keyboard layout the password is typed in, as macOS keeps it: the
//! lock and login screens come up in the layout the password last went
//! through, whatever the desktop used, and the desktop gets its own layout
//! back after the unlock. The layout is remembered by name («ru», not its
//! place in the list), in `$XDG_STATE_HOME/nova/password-layout`: read on
//! the setup thread, written by NovaOS's disk writer.

use crate::state::NovaState;
use std::path::PathBuf;

/// Where the password's layout is kept.
fn file() -> PathBuf {
    nova_paths::xdg::state_home().join("nova").join("password-layout")
}

/// The password's layout, if one was kept (blocking: the setup thread's).
pub(super) fn read() -> Option<String> {
    let text = std::fs::read_to_string(file()).ok()?;
    let name = text.trim();
    (!name.is_empty() && name.len() <= 64).then(|| name.to_owned())
}

/// Where `name` is in the layouts of the settings.
fn index_of(layouts: &[String], name: &str) -> Option<usize> {
    layouts.iter().position(|l| l == name)
}

/// What the lock does with the layouts: the desktop's while locked.
#[derive(Debug, Default)]
pub struct LayoutMemory {
    /// The layout the desktop had before the lock screen switched to the
    /// password's; given back after the unlock.
    before: Option<usize>,
}

impl NovaState {
    /// The layout xkb types in now.
    pub(crate) fn active_layout_index(&mut self) -> usize {
        let Some(keyboard) = self.seat.get_keyboard() else { return 0 };
        keyboard.with_xkb_state(self, |ctx| ctx.xkb().lock().map(|x| x.active_layout().0 as usize).unwrap_or(0))
    }

    /// The password's layout was read: the screen types in it now.
    pub(super) fn use_password_layout(&mut self, name: Option<String>) {
        let Some(index) = name.and_then(|n| index_of(self.settings.layouts(), &n)) else { return };
        let active = self.active_layout_index();
        if index == active {
            return;
        }
        self.lock.layouts.before.get_or_insert(active);
        self.set_layout(index);
    }

    /// The password passed in the layout typed in now: it is the one kept,
    /// and the desktop's layout comes back.
    pub(super) fn password_layout_passed(&mut self) {
        let active = self.active_layout_index();
        if let Some(name) = self.settings.layouts().get(active) {
            crate::fs::disk::write(file(), format!("{name}\n").into_bytes(), "password layout");
        }
        if let Some(before) = self.lock.layouts.before.take() {
            self.set_layout(before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_is_found_by_name_not_place() {
        let layouts = ["us".to_owned(), "ru".to_owned()];
        assert_eq!(index_of(&layouts, "ru"), Some(1));
        assert_eq!(index_of(&layouts, "ua"), None, "a layout taken out of the settings is not used");
    }
}
