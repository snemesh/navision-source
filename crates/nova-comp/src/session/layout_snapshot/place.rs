// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The snapshot and the domain, both ways and without Wayland: what the
//! desktop holds as [`Entry`]s, and the commands that put a window that
//! came back where its entry says.

use super::{
    file::{Entry, Frame, State},
    key::Key,
};
use nova_core::{Command, Desktop, Rect, WindowId, WindowState};
use std::collections::BTreeMap;

/// The entries of `windows` (each with its key) as `desktop` holds them,
/// and the desktop each monitor shows. A floating frame is kept from the
/// top left of its monitor's screen, and in the shared space for an older
/// NovaOS ([`Entry::on_screen`]).
pub fn take(desktop: &Desktop, windows: &[(WindowId, Key)]) -> (Vec<Entry>, BTreeMap<String, usize>) {
    let keys: std::collections::HashMap<WindowId, Key> = windows.iter().cloned().collect();
    let entries = windows
        .iter()
        .filter_map(|(id, key)| {
            let w = desktop.window(*id)?;
            // A dialog goes with its parent.
            if w.parent.is_some() {
                return None;
            }
            let on = desktop.output(w.output);
            let output = on.map(|o| o.name.clone()).filter(|n| !n.is_empty());
            let f = w.floating;
            let s = on.map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |o| o.screen());
            Some(Entry {
                key: key.clone(),
                output,
                workspace: w.workspace,
                frame: Some([f.x, f.y, f.w, f.h]),
                on_screen: Some([f.x - s.x, f.y - s.y, f.w, f.h]),
                state: w.state.into(),
                restore: w.restore.into(),
                tab: super::tabs::tab_of(desktop, *id, &keys),
            })
        })
        .collect();
    let outputs = desktop.outputs().iter().filter(|o| !o.name.is_empty()).map(|o| (o.name.clone(), o.active_workspace())).collect();
    (entries, outputs)
}

/// What of `desktop` the snapshot of `windows` holds, in a number: each
/// window's monitor, desktop, floating frame, states and whether it is a
/// dialog, and the desktop each monitor shows. A title, the focus or the
/// stacking order changes nothing of it, so nothing is written for them.
pub fn shape(desktop: &Desktop, windows: impl Iterator<Item = WindowId>) -> u64 {
    use std::hash::{Hash, Hasher};
    let one = |f: &dyn Fn(&mut std::collections::hash_map::DefaultHasher)| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        f(&mut h);
        h.finish()
    };
    // Summed: the order the windows come in does not matter.
    let mut sum = 0u64;
    for id in windows {
        let Some(w) = desktop.window(id) else { continue };
        let f = w.floating;
        sum = sum.wrapping_add(one(&|h| {
            (id.0, w.output, w.workspace, w.parent.is_some(), State::from(w.state), State::from(w.restore)).hash(h);
            // Its tabs: which window's, where among them, shown or not.
            desktop.tabs(id).map(|(ids, shown)| (ids[0].0, ids.iter().position(|t| *t == id), shown == id)).hash(h);
            [f.x, f.y, f.w, f.h].map(f32::to_bits).hash(h);
        }));
    }
    for o in desktop.outputs() {
        sum = sum.wrapping_add(one(&|h| (o.id, &o.name, o.active_workspace(), o.screen().x.to_bits(), o.screen().y.to_bits()).hash(h)));
    }
    sum
}

/// What puts window `id`, which just came back, where `entry` says: its
/// monitor (when it is there; else the one it opened on), its desktop,
/// its floating frame on that monitor fitted into its work area — a tiled
/// desktop stays tiled ([`Command::PlaceFloating`]) — then its state.
/// Nothing that is already so.
pub fn commands(desktop: &Desktop, id: WindowId, entry: &Entry) -> Vec<Command> {
    let Some(w) = desktop.window(id) else { return Vec::new() };
    let mut out = Vec::new();
    let output = entry.output.as_deref().and_then(|n| desktop.output_named(n)).map_or(w.output, |o| o.id);
    if output != w.output {
        out.push(Command::MoveToOutput { id, output });
    }
    if entry.workspace != w.workspace {
        out.push(Command::MoveToWorkspace { id, workspace: entry.workspace });
    }
    let screen = desktop.output(output).map(|o| o.screen());
    let frame = match (entry.frame(), screen) {
        (Some(Frame::OnScreen(r)), Some(s)) => Some(Rect::new(s.x + r.x, s.y + r.y, r.w, r.h)),
        (Some(Frame::Shared(r)), _) => Some(r),
        _ => None,
    };
    if let Some(frame) = frame.and_then(|f| desktop.fitted(id, output, f)).filter(|&f| f != w.floating) {
        out.push(Command::PlaceFloating { id, frame });
    }
    let maximized = entry.state == State::Maximized || (entry.state == State::Fullscreen && entry.restore == State::Maximized);
    // A window that opened maximized on its own floats again, as it was.
    if maximized != (w.state == WindowState::Maximized) && w.state != WindowState::Fullscreen {
        out.push(Command::ToggleMaximize(id));
    }
    if entry.state == State::Fullscreen && w.state != WindowState::Fullscreen {
        out.push(Command::ToggleFullscreen(id));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::LayoutConfig;

    fn desktop() -> Desktop {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let mut d = Desktop::new(LayoutConfig { work_area: Rect::new(12.0, 50.0, 1896.0, 934.0), screen, gap: 10.0, min_size: (320.0, 200.0) }, 3);
        d.add_output("HDMI-A-1", screen, Rect::new(12.0, 50.0, 1896.0, 934.0));
        d.add_output("DP-1", Rect::new(1920.0, 0.0, 1280.0, 1024.0), Rect::new(1932.0, 50.0, 1256.0, 900.0));
        d
    }

    fn apply(d: &mut Desktop, cmds: Vec<Command>) {
        for c in cmds {
            d.apply(c);
        }
    }

    #[test]
    fn a_window_that_comes_back_goes_where_it_was() {
        let mut before = desktop();
        let (id, _) = before.open("Files", "nova-files", Some((800.0, 600.0)));
        let dp = before.output_named("DP-1").unwrap().id;
        apply(&mut before, vec![Command::MoveToOutput { id, output: dp }, Command::MoveToWorkspace { id, workspace: 2 }, Command::ResizeTo { id, frame: Rect::new(2000.0, 100.0, 700.0, 500.0) }, Command::ToggleMaximize(id)]);
        let key = Key::App { pid: 4, app_id: "nova-files".into(), nth: 0 };
        let (entries, _) = take(&before, &[(id, key)]);
        assert_eq!(entries.len(), 1);
        assert_eq!((entries[0].output.as_deref(), entries[0].workspace, entries[0].state), (Some("DP-1"), 2, State::Maximized));

        // A new NovaOS: the window opens wherever, then goes back.
        let mut after = desktop();
        let (id, _) = after.open("Files", "nova-files", Some((800.0, 600.0)));
        let cmds = commands(&after, id, &entries[0]);
        apply(&mut after, cmds);
        let w = after.window(id).unwrap();
        assert_eq!((w.output, w.workspace, w.state), (after.output_named("DP-1").unwrap().id, 2, WindowState::Maximized));
        assert_eq!(w.floating, Rect::new(2000.0, 100.0, 700.0, 500.0), "and comes back to that frame when unmaximized");
        assert!(commands(&after, id, &entries[0]).is_empty(), "nothing more once it is there");
    }

    #[test]
    fn a_monitor_that_is_not_there_keeps_the_window_where_it_opens() {
        let mut d = desktop();
        let (id, _) = d.open("T", "nova-term-1", None);
        let here = d.window(id).unwrap().output;
        let entry = Entry { key: Key::Terminal { session: "1".into() }, output: Some("eDP-1".into()), workspace: 1, frame: None, on_screen: None, state: State::Fullscreen, restore: State::Floating, tab: None };
        let cmds = commands(&d, id, &entry);
        assert_eq!(cmds, vec![Command::MoveToWorkspace { id, workspace: 1 }, Command::ToggleFullscreen(id)]);
        apply(&mut d, cmds);
        assert_eq!(d.window(id).unwrap().output, here);
    }

    /// A window floating at `frame` of DP-1, as the last run left it.
    fn entry_on_dp(frame: Rect) -> Entry {
        let mut before = desktop();
        let (id, _) = before.open("Files", "nova-files", Some((800.0, 600.0)));
        let dp = before.output_named("DP-1").unwrap().id;
        apply(&mut before, vec![Command::MoveToOutput { id, output: dp }, Command::ResizeTo { id, frame }]);
        let (entries, _) = take(&before, &[(id, Key::App { pid: 4, app_id: "nova-files".into(), nth: 0 })]);
        entries[0].clone()
    }

    #[test]
    fn the_frame_is_kept_from_its_monitors_corner() {
        let e = entry_on_dp(Rect::new(2000.0, 100.0, 700.0, 500.0));
        assert_eq!(e.on_screen, Some([80.0, 100.0, 700.0, 500.0]));
        assert_eq!(e.frame, Some([2000.0, 100.0, 700.0, 500.0]), "and in the shared space for an older NovaOS");
    }

    #[test]
    fn a_monitor_placed_elsewhere_or_scaled_keeps_the_window_on_it_inside_its_work_area() {
        let e = entry_on_dp(Rect::new(2600.0, 400.0, 600.0, 500.0));
        // DP-1 comes back left of HDMI-A-1, at scale 2: 640 × 512 logical.
        let mut d = Desktop::new(LayoutConfig { work_area: Rect::new(12.0, 50.0, 1896.0, 934.0), screen: Rect::new(0.0, 0.0, 1920.0, 1080.0), gap: 10.0, min_size: (320.0, 200.0) }, 3);
        d.add_output("HDMI-A-1", Rect::new(0.0, 0.0, 1920.0, 1080.0), Rect::new(12.0, 50.0, 1896.0, 934.0));
        d.add_output("DP-1", Rect::new(-640.0, 0.0, 640.0, 512.0), Rect::new(-634.0, 40.0, 628.0, 400.0));
        let (id, _) = d.open("Files", "nova-files", Some((800.0, 600.0)));
        let cmds = commands(&d, id, &e);
        apply(&mut d, cmds);
        let w = d.window(id).unwrap();
        assert_eq!(w.output, d.output_named("DP-1").unwrap().id);
        assert_eq!(w.floating, Rect::new(-606.0, 40.0, 600.0, 400.0), "on that monitor, fitted into its work area: against its right edge, as tall as it is");
        assert!(commands(&d, id, &e).is_empty(), "nothing more once it is there");
    }

    #[test]
    fn a_window_whose_monitor_is_gone_stays_on_the_one_it_opened_on_fitted() {
        let e = entry_on_dp(Rect::new(2900.0, 700.0, 300.0, 300.0));
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let mut d = Desktop::new(LayoutConfig { work_area: Rect::new(12.0, 50.0, 1896.0, 934.0), screen, gap: 10.0, min_size: (320.0, 200.0) }, 3);
        d.add_output("HDMI-A-1", screen, Rect::new(12.0, 50.0, 1896.0, 934.0));
        let (id, _) = d.open("Files", "nova-files", Some((800.0, 600.0)));
        let cmds = commands(&d, id, &e);
        apply(&mut d, cmds);
        let w = d.window(id).unwrap();
        // (980, 700) from the corner of HDMI-A-1, the width at the least
        // size, up to the work area's bottom (984).
        assert_eq!((w.output, w.floating), (d.output_named("HDMI-A-1").unwrap().id, Rect::new(980.0, 684.0, 320.0, 300.0)));
    }

    #[test]
    fn a_tiled_desktop_stays_tiled_when_a_window_comes_back() {
        let e = Entry { workspace: 0, ..entry_on_dp(Rect::new(2000.0, 100.0, 700.0, 500.0)) };
        let mut d = desktop();
        let (_a, _) = d.open("A", "a", None);
        d.apply(Command::ToggleTiling);
        let (id, _) = d.open("Files", "nova-files", Some((800.0, 600.0)));
        let cmds = commands(&d, id, &e);
        apply(&mut d, cmds);
        assert!(d.window(id).unwrap().output == d.output_named("DP-1").unwrap().id);
        let hdmi = d.output_named("HDMI-A-1").unwrap();
        assert!(hdmi.tiled_on(0), "the desktop it left stays tiled");
        // Back on a tiled desktop of its own monitor: that stays tiled too.
        let mut d = desktop();
        let dp = d.output_named("DP-1").unwrap().id;
        d.apply(Command::FocusOutput(dp));
        let (_a, _) = d.open("A", "a", None);
        d.apply(Command::ToggleTiling);
        let (id, _) = d.open("Files", "nova-files", Some((800.0, 600.0)));
        let cmds = commands(&d, id, &e);
        apply(&mut d, cmds);
        assert!(d.output(dp).unwrap().tiled_on(0), "a tiled desktop is not untiled by a window coming back");
    }

    #[test]
    fn an_older_snapshots_frame_in_the_shared_space_is_fitted_too() {
        let e = Entry { on_screen: None, ..entry_on_dp(Rect::new(2000.0, 100.0, 700.0, 500.0)) };
        let mut d = desktop();
        let (id, _) = d.open("Files", "nova-files", Some((800.0, 600.0)));
        let cmds = commands(&d, id, &e);
        apply(&mut d, cmds);
        assert_eq!(d.window(id).unwrap().floating, Rect::new(2000.0, 100.0, 700.0, 500.0));
    }

    #[test]
    fn the_shape_changes_with_a_place_and_not_with_a_title_or_the_focus() {
        let mut d = desktop();
        let (a, _) = d.open("A", "a", Some((800.0, 600.0)));
        let (b, _) = d.open("B", "b", Some((800.0, 600.0)));
        let of = |d: &Desktop| shape(d, [a, b].into_iter());
        let before = of(&d);
        assert_eq!(shape(&d, [b, a].into_iter()), before, "in any order");
        d.apply(Command::SetTitle { id: a, title: "A — 2".into() });
        d.apply(Command::Focus(a));
        assert_eq!(of(&d), before, "a title and the focus are not the layout");
        d.apply(Command::MoveBy { id: a, dx: 10.0, dy: 0.0 });
        assert_ne!(of(&d), before, "a move is");
        let moved = of(&d);
        d.apply(Command::SwitchWorkspace(1));
        assert_ne!(of(&d), moved, "and the desktop shown");
    }

    #[test]
    fn the_desktop_each_monitor_shows_is_taken() {
        let mut d = desktop();
        d.apply(Command::SwitchWorkspace(1));
        let (_, outputs) = take(&d, &[]);
        assert_eq!(outputs.len(), 2);
        assert!(outputs.values().any(|&ws| ws == 1), "{outputs:?}");
    }
}
