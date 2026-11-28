// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dock and minimized windows: a click on an app's icon minimizes its
//! window when that window is on screen with the keyboard (as a taskbar
//! button does), and brings back its latest minimized window when the app
//! has none on screen; and where an app's icon is, for windows to fly to.

use crate::state::NovaState;
use nova_anim::RectF;
use nova_core::{Command, OutputId, WindowId};
use nova_shell_ui::{dock_action, Action, Prim, Scene};

/// What a click on an app's dock icon does to the app's windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockClick {
    /// Its window with the keyboard goes into the dock.
    Minimize(WindowId),
    /// It has nothing on screen: its latest minimized window comes back.
    Restore(WindowId),
    /// The icon does what it always does (focus, launch, open).
    Pass,
}

/// What the click does: `focused` has the keyboard, `shown` are on the
/// desktop shown, `minimized` minimized there (the latest last), and
/// `of_app` tells the app's windows. Minimizing needs the click on the dock
/// itself (`on_dock`), not on another button with the same action.
pub fn dock_click(focused: Option<WindowId>, shown: &[WindowId], minimized: &[WindowId], on_dock: bool, of_app: impl Fn(WindowId) -> bool) -> DockClick {
    if let Some(f) = focused.filter(|&f| on_dock && of_app(f) && shown.contains(&f)) {
        return DockClick::Minimize(f);
    }
    if shown.iter().any(|&id| of_app(id)) {
        return DockClick::Pass;
    }
    minimized.iter().rev().copied().find(|&id| of_app(id)).map_or(DockClick::Pass, DockClick::Restore)
}

impl NovaState {
    /// A click with `action` on the shell: what it does to minimized
    /// windows and to the window with the keyboard ([`dock_click`]). True
    /// when it did something, and the action must not run as well.
    pub(crate) fn minimize_click(&mut self, action: &Action) -> bool {
        if !matches!(action, Action::Launch(_) | Action::OpenFiles | Action::OpenEditor | Action::OpenMonitor | Action::OpenBrain | Action::Settings(nova_shell_ui::SettingsAction::Open) | Action::Unavailable(_) | Action::FocusApp(_)) {
            return false;
        }
        let output = self.wm.desktop().active_output();
        let shown: Vec<WindowId> = self.wm.desktop().output_placements(output).iter().map(|p| p.id).collect();
        let minimized = self.wm.desktop().minimized_on(output);
        let of_app = |id: WindowId| dock_action(self.wm.app_id(id)).as_ref() == Some(action);
        match dock_click(self.wm.desktop().focused(), &shown, &minimized, self.pointer_on_dock(), of_app) {
            DockClick::Minimize(id) => self.exec(Command::Minimize(id)),
            DockClick::Restore(id) => self.exec(Command::Focus(id)),
            DockClick::Pass => return false,
        }
        true
    }

    /// Whether the pointer is on the dock as last drawn.
    fn pointer_on_dock(&self) -> bool {
        let pos = self.input.pointer_pos();
        let Some(output) = self.wm.desktop().output_at(pos.x, pos.y) else { return false };
        let screen = self.wm.screen(output);
        let (x, y) = (pos.x as f32 - screen.x, pos.y as f32 - screen.y);
        self.shell.scene(output).and_then(dock_rect).is_some_and(|d| x >= d.x && x < d.x + d.w && y >= d.y && y < d.y + d.h)
    }

    /// Where the dock icon of `id`'s app is, in the shared logical space:
    /// as last drawn on the dock's output (below the screen while the dock
    /// is away), or where the dock's middle would be.
    pub(crate) fn dock_icon(&self, id: WindowId) -> RectF {
        let output: OutputId = self.wm.heads().iter().find(|h| h.dock).map_or_else(|| self.wm.desktop().active_output(), |h| h.id);
        let screen = self.wm.screen(output);
        let action = dock_action(self.wm.app_id(id));
        let drawn = self.shell.scene(output).and_then(|scene| {
            let dock = dock_rect(scene)?;
            let inside = |r: RectF| r.x >= dock.x && r.x + r.w <= dock.x + dock.w && r.y >= dock.y && r.y + r.h <= dock.y + dock.h;
            let icon = scene.hits.iter().find(|h| Some(&h.action) == action.as_ref() && inside(h.rect)).map(|h| h.rect);
            // An app without an icon of its own goes into the dock's middle.
            Some(icon.unwrap_or(RectF::new(dock.x + dock.w / 2.0 - dock.h / 2.0, dock.y, dock.h, dock.h)))
        });
        let local = drawn.unwrap_or_else(|| {
            let zone = self.wm.head(output).map_or(screen, |h| h.zone);
            RectF::new(zone.x - screen.x + zone.w / 2.0 - 28.0, zone.y - screen.y + zone.h - 70.0, 56.0, 56.0)
        });
        RectF::new(local.x + screen.x, local.y + screen.y, local.w, local.h)
    }
}

/// The dock's plate in `scene`, in its output's coordinates.
fn dock_rect(scene: &Scene) -> Option<RectF> {
    scene.prims.iter().find_map(|p| match p {
        Prim::Plate { id, rect, .. } if id == "dock" => Some(*rect),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: WindowId = WindowId(1);
    const B: WindowId = WindowId(2);
    const OTHER: WindowId = WindowId(9);

    /// Windows 1 and 2 are the app's; 9 is another app's.
    fn of_app(id: WindowId) -> bool {
        id != OTHER
    }

    #[test]
    fn the_icon_of_the_app_in_front_minimizes_its_window() {
        assert_eq!(dock_click(Some(B), &[A, B, OTHER], &[], true, of_app), DockClick::Minimize(B), "the one with the keyboard, not the others");
        assert_eq!(dock_click(Some(B), &[A, B], &[], false, of_app), DockClick::Pass, "the same action off the dock (the top bar) does not");
    }

    #[test]
    fn an_app_behind_another_comes_forward_as_before() {
        assert_eq!(dock_click(Some(OTHER), &[A, OTHER], &[B], true, of_app), DockClick::Pass, "its window on screen is focused as always");
        assert_eq!(dock_click(None, &[A], &[], true, of_app), DockClick::Pass, "nothing focused: it comes forward");
    }

    #[test]
    fn an_app_with_nothing_on_screen_gets_its_latest_minimized_window_back() {
        assert_eq!(dock_click(Some(OTHER), &[OTHER], &[A, OTHER, B], true, of_app), DockClick::Restore(B));
        assert_eq!(dock_click(None, &[], &[A], false, of_app), DockClick::Restore(A), "from the top bar too");
        assert_eq!(dock_click(Some(OTHER), &[OTHER], &[OTHER], true, of_app), DockClick::Pass, "nothing of its own: it launches");
    }
}
