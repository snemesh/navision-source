// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where things are: windows with their frames and monitors with their
//! place on the desktop, so an agent can map windows to screenshots and
//! frames to `set_window_frame`.

use super::{text, Tool, ToolSet};
use crate::host::{connect, connect_user, nova, target, Target};
use nova_ipc::{Frame, OutputInfo, WindowInfo, WorkspaceInfo};
use serde_json::Value;

const COORDS: &str = "Coordinates are logical desktop pixels; a frame is x,y w×h (top left corner, size).";

pub struct Layout;

impl ToolSet for Layout {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new(
                "windows",
                "List the NovaOS windows on every desktop, bottom to top: id, desktop, monitor, frame (x,y w×h in logical desktop pixels), app, title, and whether it is focused, maximized, fullscreen or minimized (in the dock: not on screen until focus_window); plus the monitors and which desktop each shows. A screenshot of a monitor covers its frame: picture pixel × (monitor width ÷ picture width) + monitor x gives the desktop x (the same for y).",
            )
            .read_only()
            .json(),
            Tool::new("outputs", "List the monitors NovaOS drives: name and model, place and logical size on the desktop, scale, refresh, work area (between the top bar and the dock), the desktop each shows and which is active (new windows open there).")
                .read_only()
                .json(),
        ]
    }

    fn call(&self, name: &str, _args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "windows" => read().map(|(o, ws, w)| windows(&o, &ws, &w) + &whose(&target(), users_windows)),
            "outputs" => read().map(|(o, ws, _)| outputs(&o, &ws)),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

/// Monitors, desktops and windows, as the compositor has them now.
type Desk = (Vec<OutputInfo>, Vec<WorkspaceInfo>, Vec<WindowInfo>);

fn read() -> Result<Desk, String> {
    let mut c = connect()?;
    Ok((c.outputs().map_err(nova)?, c.workspaces().map_err(nova)?, c.windows().map_err(nova)?))
}

/// The `windows` answer: monitors in a line each, then windows.
pub fn windows(outputs: &[OutputInfo], workspaces: &[WorkspaceInfo], windows: &[WindowInfo]) -> String {
    let mut out = format!("{COORDS}\nMonitors:\n");
    for o in outputs {
        out.push_str(&format!("- {}: {} · scale {}{}\n", o.name, frame(o.x, o.y, o.width, o.height), o.scale, shows(o, workspaces)));
    }
    let active = workspaces.iter().find(|w| w.active).map_or(1, |w| w.workspace);
    out.push_str(&format!("Desktop {active} of {} is shown.\n", workspaces.len()));
    if windows.is_empty() {
        out.push_str("No windows are open.\n");
        return out;
    }
    out.push_str("Windows, bottom to top:\n");
    for w in windows {
        let f = w.frame;
        let flags: Vec<&str> = [(w.focused, "focused"), (w.maximized, "maximized"), (w.fullscreen, "fullscreen"), (w.minimized, "minimized")].into_iter().filter(|(on, _)| *on).map(|(_, f)| f).collect();
        let flags = if flags.is_empty() { String::new() } else { format!(" · {}", flags.join(", ")) };
        let monitor = if w.output.is_empty() { String::new() } else { format!(" · {}", w.output) };
        out.push_str(&format!("- id {} · desktop {}{monitor} · {} · {} · {}{flags}\n", w.id, w.workspace, frame(f.x, f.y, f.w, f.h), w.app_id, w.title));
    }
    out
}

/// Where the user's windows are, when a testing desktop's `windows` names them.
const NOT_HERE: &str = "They are not here: desk_use(\"user\") acts on them, only for what the user asked to be done to their own \
windows (NovaOS asks them first).";

/// How many of the user's windows a testing desktop's `windows` names.
const USERS_SHOWN: usize = 12;

/// Whose desktop the `windows` answer is (#1335): on a testing desktop, a
/// line naming it and the user's own windows (`users`, read only when on
/// one), so that a model asked about a window of the user's does not answer
/// «there is none» from an empty testing desktop. Nothing on the user's.
pub fn whose(target: &Target, users: impl FnOnce() -> Option<Vec<WindowInfo>>) -> String {
    if matches!(target, Target::User | Target::Automatic) {
        return String::new();
    }
    let mut out = format!("This is {}, a desktop of its own, not the user's.", target.name());
    let users: Vec<WindowInfo> = users().unwrap_or_default().into_iter().filter(|w| !testing_frame(w)).collect();
    if users.is_empty() {
        out.push_str(" The user's desktop has no windows.\n");
        return out;
    }
    let named: Vec<String> = users.iter().take(USERS_SHOWN).map(|w| format!("{} «{}»", w.app_id, w.title)).collect();
    let more = users.len().saturating_sub(USERS_SHOWN);
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    out.push_str(&format!(" The user's own desktop has {} window(s): {}{more}. {NOT_HERE}\n", users.len(), named.join(", ")));
    out
}

/// The user's own windows, whatever the tools act on; none when NovaOS does not answer.
fn users_windows() -> Option<Vec<WindowInfo>> {
    connect_user().and_then(|mut c| c.windows().map_err(nova)).ok()
}

/// A window of the user's desktop that is a testing desktop itself.
fn testing_frame(w: &WindowInfo) -> bool {
    w.app_id.starts_with("nova-stand-") || w.app_id == "nova-agent-desk"
}

/// The `outputs` answer: each monitor in full.
pub fn outputs(outputs: &[OutputInfo], workspaces: &[WorkspaceInfo]) -> String {
    let mut out = format!("{COORDS}\n");
    if outputs.is_empty() {
        out.push_str("No monitors.\n");
    }
    for o in outputs {
        let who = [o.make.as_str(), o.model.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
        let who = if who.is_empty() { String::new() } else { format!(" ({who})") };
        let hz = if o.refresh_mhz > 0 { format!(", {:.0} Hz", o.refresh_mhz as f64 / 1000.0) } else { String::new() };
        let Frame { x, y, w, h } = o.work_area;
        out.push_str(&format!("- {}{who}: {} · scale {}{hz} · work area {}{}\n", o.name, frame(o.x, o.y, o.width, o.height), o.scale, frame(x, y, w, h), shows(o, workspaces)));
        if let Some(mode) = o.modes.iter().find(|m| m.current) {
            out.push_str(&format!("  mode {}×{}@{:.0} of {} it offers\n", mode.width, mode.height, mode.refresh_mhz as f64 / 1000.0, o.modes.len()));
        }
    }
    out
}

/// ` · desktop N (tiled) · active`: what a monitor shows.
fn shows(o: &OutputInfo, workspaces: &[WorkspaceInfo]) -> String {
    let mut s = String::new();
    if o.workspace > 0 {
        let tiled = workspaces.iter().find(|w| w.workspace == o.workspace && w.tiled && (w.output.is_empty() || w.output == o.name));
        let how = match tiled {
            Some(w) if !w.layout.is_empty() => format!(" (tiled: {})", w.layout),
            Some(_) => " (tiled)".into(),
            None => String::new(),
        };
        s.push_str(&format!(" · desktop {}{how}", o.workspace));
    }
    if o.active {
        s.push_str(" · active");
    }
    s
}

/// `x,y w×h`, whole pixels.
fn frame(x: f32, y: f32, w: f32, h: f32) -> String {
    let r = |v: f32| v.round() as i64;
    format!("{},{} {}×{}", r(x), r(y), r(w), r(h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};

    fn output(name: &str, x: f32, active: bool, workspace: usize) -> OutputInfo {
        from_value(json!({
            "name": name, "width": 1920.0, "height": 1080.0, "scale": 1.5, "refresh_mhz": 59_951,
            "work_area": { "x": x, "y": 32.0, "w": 1920.0, "h": 980.0 }, "x": x, "y": 0.0,
            "active": active, "workspace": workspace, "make": "Dell", "model": "U2720Q",
            "modes": [{ "width": 2880, "height": 1620, "refresh_mhz": 59_951, "current": true }],
        }))
        .unwrap()
    }

    fn window(id: u64, x: f32, focused: bool) -> WindowInfo {
        from_value(json!({
            "id": id, "title": "Notes", "app_id": "org.gnome.TextEditor", "workspace": 1,
            "frame": { "x": x, "y": 40.4, "w": 800.0, "h": 600.0 }, "focused": focused, "maximized": false,
            "builtin": false, "output": "DP-1",
        }))
        .unwrap()
    }

    fn workspaces() -> Vec<WorkspaceInfo> {
        from_value(json!([
            { "workspace": 1, "active": true, "tiled": true, "windows": [3, 4], "output": "DP-1" },
            { "workspace": 2, "active": false, "tiled": false, "windows": [], "output": "HDMI-A-1" },
        ]))
        .unwrap()
    }

    #[test]
    fn windows_show_frames_and_monitors() {
        let text = windows(&[output("DP-1", 0.0, true, 1), output("HDMI-A-1", 1920.0, false, 2)], &workspaces(), &[window(3, -0.2, false), window(4, 100.0, true)]);
        assert!(text.contains("- DP-1: 0,0 1920×1080 · scale 1.5 · desktop 1 (tiled) · active\n"), "{text}");
        assert!(text.contains("- HDMI-A-1: 1920,0 1920×1080 · scale 1.5 · desktop 2\n"), "{text}");
        assert!(text.contains("Desktop 1 of 2 is shown."), "{text}");
        assert!(text.contains("- id 3 · desktop 1 · DP-1 · 0,40 800×600 · org.gnome.TextEditor · Notes\n"), "no -0: {text}");
        assert!(text.contains("- id 4 · desktop 1 · DP-1 · 100,40 800×600 · org.gnome.TextEditor · Notes · focused\n"), "{text}");
    }

    #[test]
    fn a_tiled_desktop_names_its_layout() {
        let mut ws = workspaces();
        ws[0].layout = "master".into();
        let text = windows(&[output("DP-1", 0.0, true, 1)], &ws, &[]);
        assert!(text.contains("desktop 1 (tiled: master) · active"), "{text}");
    }

    #[test]
    fn a_testing_desktop_says_whose_it_is_and_names_the_users_windows() {
        // #1335: an empty testing desktop answered «no windows» while the user had Files open.
        let mut files = window(7, 0.0, true);
        (files.app_id, files.title) = ("nova-files".into(), "Документы".into());
        let mut stand = window(8, 0.0, false);
        stand.app_id = "nova-stand-fix".into();
        let agent = Target::Agent("/r/comp.sock".into());
        let text = whose(&agent, || Some(vec![files, stand]));
        assert!(text.starts_with("This is your desktop («Стол агента»), a desktop of its own, not the user's."), "{text}");
        assert!(text.contains("has 1 window(s): nova-files «Документы».") && text.contains("desk_use(\"user\")"), "{text}");
        assert!(!text.contains("nova-stand-fix"), "a testing desktop's own frame is no window of the user's: {text}");
        assert!(whose(&agent, || Some(vec![])).contains("The user's desktop has no windows."));
        let many: Vec<WindowInfo> = (0..20).map(|i| window(i, 0.0, false)).collect();
        assert!(whose(&agent, || Some(many)).contains("and 8 more."));
        assert_eq!(whose(&Target::User, || panic!("the user's desktop needs no second read")), "");
    }

    #[test]
    fn no_windows_is_said() {
        let text = windows(&[output("DP-1", 0.0, true, 1)], &workspaces(), &[]);
        assert!(text.ends_with("No windows are open.\n"), "{text}");
    }

    #[test]
    fn outputs_in_full() {
        let text = outputs(&[output("DP-1", 0.0, true, 1)], &workspaces());
        assert!(text.contains("- DP-1 (Dell U2720Q): 0,0 1920×1080 · scale 1.5, 60 Hz · work area 0,32 1920×980 · desktop 1 (tiled) · active\n"), "{text}");
        assert!(text.contains("  mode 2880×1620@60 of 1 it offers\n"), "{text}");
    }
}
