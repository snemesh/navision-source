// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Read access for adapters that report the whole state, not just what
//! the active output shows: the control socket, taskbars.

use super::{Desktop, Output, WindowId};
use crate::Rect;

impl Output {
    /// The windows of `workspace` that float over its tiles because they
    /// do not fit one at their minimum.
    pub fn aside(&self, workspace: usize) -> &[WindowId] {
        self.workspaces.get(workspace).map_or(&[], |ws| ws.aside())
    }
}

impl Desktop {
    /// Windows of `workspace` of the active output, bottom to top; none
    /// past the last workspace.
    pub fn stack(&self, workspace: usize) -> &[WindowId] {
        self.outputs[self.active].stack(workspace)
    }

    /// Whether `workspace` of the active output is tiled.
    pub fn tiled_on(&self, workspace: usize) -> bool {
        self.outputs[self.active].tiled_on(workspace)
    }

    /// Every window, output by output and workspace by workspace, each
    /// workspace bottom to top and then its minimized windows, the tabs
    /// behind a window right after it, dialogs right after the window they
    /// belong to.
    pub fn all_windows(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.outputs.iter().flat_map(|o| o.workspaces.iter().flat_map(|ws| ws.windows().flat_map(|id| self.with_tabs(id)).flat_map(|id| self.family(id))))
    }

    /// Frame of a window on any workspace: where it is drawn, or will be
    /// once its workspace is shown.
    pub fn frame(&self, id: WindowId) -> Option<Rect> {
        self.frame_of_any(id)
    }

    /// A count that moves whenever a window opens, closes or takes
    /// another app id: an adapter that follows which apps run (the dock's
    /// icons) looks again only when it differs from the one it last saw.
    pub fn apps_seen(&self) -> u64 {
        self.apps
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::desktop;
    use crate::Command;

    #[test]
    fn the_apps_count_moves_with_windows_and_app_ids_only() {
        let mut d = desktop();
        let start = d.apps_seen();
        let (a, _) = d.open("a", "foot", None);
        let opened = d.apps_seen();
        assert_ne!(opened, start, "a window opened");
        d.apply(Command::SetTitle { id: a, title: "b".into() });
        d.apply(Command::ToggleMaximize(a));
        d.apply(Command::SetAppId { id: a, app_id: "foot".into() });
        assert_eq!(d.apps_seen(), opened, "a title, a size and the same app id are not news");
        d.apply(Command::SetAppId { id: a, app_id: "gimp".into() });
        let renamed = d.apps_seen();
        assert_ne!(renamed, opened, "another app id");
        d.closed(a);
        let closed = d.apps_seen();
        assert_ne!(closed, renamed, "a window closed");
        d.closed(a);
        assert_eq!(d.apps_seen(), closed, "closing it again changes nothing");
    }
}
