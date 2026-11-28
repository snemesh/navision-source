// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! In what order the bar shows the icons: as the programs came, except that
//! copies of one program stand together, by the desktop of their profile.
//! Claude runs a copy per desktop (`scripts/nova-claude`), and their icons
//! come in whatever order the copies started; the first icon is desktop 1's.

use crate::session::claude_desks::profile_desk;
use nova_shell_ui::TrayIcon;

/// The desktop of the profile process `pid` runs, for ordering its icon:
/// Claude's `--user-data-dir=…/Claude-N` is desktop N, any other program 1
/// (so its copies keep the order they came in). `None`: unreadable.
pub(super) fn desk_of(pid: Option<u32>) -> Option<usize> {
    let pid = i32::try_from(pid?).ok()?;
    profile_desk(&crate::lock::cmdline(pid))
}

/// `icons` in the bar's order. A program stands where its first copy came;
/// its copies (icons of the same name) follow it, by `desk`, those without
/// one last.
pub(super) fn arrange(icons: &mut [TrayIcon], desk: impl Fn(u64) -> Option<usize>) {
    let first = |name: &str| icons.iter().position(|i| i.name == name).unwrap_or(0);
    let mut keys: Vec<(usize, usize, usize, u64)> =
        icons.iter().enumerate().map(|(at, i)| (first(&i.name), desk(i.id).unwrap_or(usize::MAX), at, i.id)).collect();
    keys.sort_unstable();
    let order: Vec<u64> = keys.into_iter().map(|(.., id)| id).collect();
    icons.sort_by_key(|i| order.iter().position(|&id| id == i.id));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(id: u64, name: &str) -> TrayIcon {
        TrayIcon { id, icon: None, name: name.into() }
    }

    fn ids(icons: &[TrayIcon]) -> Vec<u64> {
        icons.iter().map(|i| i.id).collect()
    }

    #[test]
    fn copies_of_a_program_go_by_their_desktop() {
        // Claude of desktop 3 started first, then Telegram, then desktops 1 and 2.
        let mut icons = vec![icon(1, "Claude"), icon(2, "Telegram"), icon(3, "Claude"), icon(4, "Claude")];
        let desk = |id| match id {
            1 => Some(2),
            3 => Some(0),
            4 => Some(1),
            _ => Some(0),
        };
        arrange(&mut icons, desk);
        assert_eq!(ids(&icons), [3, 4, 1, 2], "Claude stands where it came, desktop 1 first; Telegram after it");
    }

    #[test]
    fn other_programs_keep_the_order_they_came_in() {
        let mut icons = vec![icon(5, "nm-applet"), icon(2, "Telegram"), icon(9, "Steam")];
        arrange(&mut icons, |_| Some(0));
        assert_eq!(ids(&icons), [5, 2, 9]);
        let mut icons = vec![icon(1, "Claude"), icon(2, "Claude"), icon(3, "Claude")];
        arrange(&mut icons, |id| (id != 1).then_some(0));
        assert_eq!(ids(&icons), [2, 3, 1], "a copy whose desktop is unknown goes last");
    }
}
