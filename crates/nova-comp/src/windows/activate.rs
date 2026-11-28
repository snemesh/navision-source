// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window brought forward wherever it is — on its monitor, its desktop
//! shown there — for every caller: xdg-activation, other programs' taskbars,
//! the tray, pinned windows, the dock, the command bar
//! (`NovaState::activate_window` runs it).

use nova_core::{Command, Desktop, WindowId};

/// What activating a window takes: its output's desktop first, then focus.
/// The domain focuses a window only while its desktop is shown on its own
/// output, which need not be the one the user works on.
pub fn activate(d: &Desktop, id: WindowId) -> Vec<Command> {
    let Some(w) = d.window(id) else { return Vec::new() };
    let mut cmds = Vec::new();
    if d.output(w.output).is_some_and(|o| o.active_workspace() != w.workspace) {
        if w.output != d.active_output() {
            cmds.push(Command::FocusOutput(w.output));
        }
        cmds.push(Command::SwitchWorkspace(w.workspace));
    }
    cmds.push(Command::Focus(id));
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::{LayoutConfig, OutputId, Rect};

    /// Two monitors side by side, A (with the user) and B, each on desktop 0; window `w` on B.
    fn two_monitors() -> (Desktop, OutputId, OutputId, WindowId) {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let area = Rect::new(12.0, 50.0, 1896.0, 934.0);
        let mut d = Desktop::new(LayoutConfig { work_area: area, screen, gap: 10.0, min_size: (320.0, 200.0) }, 4);
        d.add_output("A", screen, area);
        d.add_output("B", Rect::new(1920.0, 0.0, 1920.0, 1080.0), Rect::new(1932.0, 50.0, 1896.0, 934.0));
        let a = d.output_named("A").unwrap().id;
        let b = d.output_named("B").unwrap().id;
        let (w, _) = d.open("browser", "chrome", Some((800.0, 600.0)));
        d.apply(Command::MoveToOutput { id: w, output: b });
        d.apply(Command::FocusOutput(a));
        (d, a, b, w)
    }

    /// What `NovaState::activate_window` does, on the domain alone.
    fn activate_window(d: &mut Desktop, id: WindowId) {
        for cmd in activate(d, id) {
            d.apply(cmd);
        }
    }

    #[test]
    fn a_window_on_another_monitors_hidden_desktop_is_shown_there_and_focused() {
        let (mut d, a, b, w) = two_monitors();
        d.apply(Command::MoveToWorkspace { id: w, workspace: 1 });
        assert_eq!(d.active_output(), a);
        assert_eq!(d.window(w).map(|x| (x.output, x.workspace)), Some((b, 1)));
        activate_window(&mut d, w);
        assert_eq!(d.focused(), Some(w), "the window is not focused");
        assert_eq!(d.output(b).unwrap().active_workspace(), 1, "its monitor does not show its desktop");
        assert_eq!(d.output(a).unwrap().active_workspace(), 0, "the user's monitor went to another desktop");
    }

    #[test]
    fn a_window_shown_on_another_monitor_leaves_the_users_monitor_alone() {
        let (mut d, a, b, w) = two_monitors();
        d.apply(Command::SwitchWorkspace(2));
        assert_eq!((d.output(a).unwrap().active_workspace(), d.output(b).unwrap().active_workspace()), (2, 0));
        activate_window(&mut d, w);
        assert_eq!(d.focused(), Some(w));
        assert_eq!(d.output(a).unwrap().active_workspace(), 2, "the user's monitor jumped to the window's desktop");
    }
}
