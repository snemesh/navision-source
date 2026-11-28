// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Acting on the desktop: focus, close, place and size windows, switch and
//! tile desktops, start programs, show folders in Files.

use super::{text, Args, Tool, ToolSet};
use crate::host::{connect, nova};
use nova_ipc::{Frame, Request};
use serde_json::Value;

const WINDOW_ID: &str = "Window id from the windows tool";

pub struct Desktop;

impl ToolSet for Desktop {
    fn tools(&self) -> Vec<Value> {
        let px = "logical desktop pixels, as the windows tool reports frames";
        [
            Tool::new("focus_window", "Bring a NovaOS window forward and give it the keyboard (switching to its desktop); a minimized window comes back from the dock.").arg("id", "integer", WINDOW_ID),
            Tool::new("close_window", "Ask a NovaOS window to close, as its close button does; its app may still ask to save.").arg("id", "integer", WINDOW_ID),
            Tool::new(
                "set_window_frame",
                "Move and resize a NovaOS window to a frame: x, y of its top left corner and its width and height, in logical desktop pixels (the frames the windows tool reports; outputs gives each monitor's place). The window floats from then on, and NovaOS keeps it inside its monitor's work area (between the top bar and the dock): to another monitor, move_window with monitor first.",
            )
            .arg("id", "integer", WINDOW_ID)
            .arg("x", "number", &format!("Left edge, {px}"))
            .arg("y", "number", &format!("Top edge, {px}"))
            .arg("w", "number", "Width, logical pixels")
            .arg("h", "number", "Height, logical pixels"),
            Tool::new("maximize_window", "Maximize a NovaOS window to its monitor's work area, or restore it if it is maximized (a toggle: check windows first).").arg("id", "integer", WINDOW_ID),
            Tool::new("minimize_window", "Minimize a NovaOS window into the dock, as its «—» button does; focus_window brings it back where it was (windows says which are minimized).").arg("id", "integer", WINDOW_ID),
            Tool::new("fullscreen_window", "Make a NovaOS window cover its whole monitor, top bar and dock included, or bring it back from fullscreen (a toggle: check windows first).").arg("id", "integer", WINDOW_ID),
            Tool::new("toggle_tiling", "Tile the windows of the shown desktop side by side, or let them float again (a toggle: windows tells whether the desktop is tiled)."),
            Tool::new(
                "set_layout",
                "Tile the shown NovaOS desktop with a layout and set its numbers; what is left out stays, and the desktop stays tiled. Layouts: columns (the default: up to three columns, then a stack in the third), master (master windows in a column, the rest stacked beside them; on an upright monitor the master is on top), centered (the master in the middle, the stack shared left and right: good on wide monitors), dwindle (each window halves the room left), spiral (the halves turn round the middle), grid (rows and columns without holes), monocle (every window fills the screen, the focused one on top). windows tells each desktop's layout.",
            )
            .optional("layout", "string", "columns, master, centered, dwindle, spiral, grid or monocle")
            .optional("masters", "integer", "Windows in the master area (master and centered); 0 puts all in the stack")
            .optional("ratio", "number", "The master area's share of the screen, 0.1 to 0.9 (master, centered; for dwindle and spiral the first window's share)"),
            Tool::new("swap_master", "Put a window's tile into the master area of its tiled NovaOS desktop (the master window swaps with the next one); the layout decides where the master is.").arg("id", "integer", WINDOW_ID),
            Tool::new("switch_desktop", "Show another NovaOS desktop on the active monitor.").arg("desktop", "integer", "Desktop number, from 1"),
            Tool::new("move_window", "Move a NovaOS window to another desktop, or to another monitor (to the desktop it shows).")
                .arg("id", "integer", WINDOW_ID)
                .optional("desktop", "integer", "Desktop number, from 1")
                .optional("monitor", "string", "A monitor's name, as outputs lists them (e.g. \"DP-1\")"),
            Tool::new(
                "run",
                "Start a program on the shown desktop as the dock starts it: \"terminal\", \"browser\" and \"claude\" are NovaOS's own, anything else is a command line split at spaces (no shell: no quotes, pipes or ~). Use launch_app for installed apps by name, and your own shell for commands whose output you need.",
            )
            .arg("command", "string", "E.g. \"terminal\" or \"gnome-calculator\""),
            Tool::new(
                "open_folder",
                "Open a folder in Files on the selected desktop (your testing desktop by default; the user's own only after desk_use user, which asks them).",
            ).arg("path", "string", "Absolute path of the folder (or ~/…)"),
        ]
        .into_iter()
        .map(Tool::json)
        .collect()
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let a = Args(args);
        let done = match name {
            "focus_window" => a.int("id").and_then(|id| act(Request::Focus { id }, "Done.")),
            "close_window" => a.int("id").and_then(|id| act(Request::Close { id }, "Asked the window to close.")),
            "set_window_frame" => frame(&a).and_then(|(id, frame)| act(Request::SetFrame { id, frame }, "Done; the windows tool shows where it ended up.")),
            "maximize_window" => a.int("id").and_then(|id| act(Request::ToggleMaximize { id }, "Toggled maximized.")),
            "minimize_window" => a.int("id").and_then(|id| act(Request::Minimize { id }, "Minimized; focus_window brings it back.")),
            "fullscreen_window" => a.int("id").and_then(|id| act(Request::ToggleFullscreen { id }, "Toggled fullscreen.")),
            "toggle_tiling" => act(Request::ToggleTiling, "Toggled tiling of the shown desktop."),
            "set_layout" => layout(&a).and_then(|req| act(req, "Done; windows shows the desktop's layout and frames.")),
            "swap_master" => a.int("id").and_then(|id| act(Request::SwapMaster { id }, "Done.")),
            "switch_desktop" => a.int("desktop").and_then(|d| act(Request::SwitchWorkspace { workspace: d as usize }, "Done.")),
            "move_window" => moving(&a).and_then(|req| act(req, "Done; windows shows where it is.")),
            "run" => command(&a).and_then(|command| act(Request::Spawn { command }, "Started.")),
            "open_folder" => a.text("path").and_then(|path| {
                let full = std::fs::canonicalize(nova_paths::xdg::expand_tilde(&path)).map_err(|e| format!("{path}: {e}"))?;
                act(Request::OpenFolder { path: full.to_string_lossy().into_owned() }, "The folder is open in Files.")
            }),
            _ => return None,
        };
        Some(done.map(|t| vec![text(t)]))
    }
}

/// Carry out a request; `done` is the answer when the compositor agrees.
pub fn act(req: Request, done: &str) -> Result<String, String> {
    connect()?.act(&req).map(|()| done.to_string()).map_err(nova)
}

/// `set_layout`'s arguments, each optional.
fn layout(a: &Args) -> Result<Request, String> {
    let given = |k: &str| !a.0[k].is_null();
    let layout = if given("layout") { Some(a.text("layout")?) } else { None };
    let masters = if given("masters") { Some(a.int("masters")? as usize) } else { None };
    let ratio = if given("ratio") { Some(a.number("ratio")? as f32) } else { None };
    Ok(Request::SetLayout { layout, masters, ratio })
}

/// `move_window`'s target: a desktop or a monitor, one of them.
fn moving(a: &Args) -> Result<Request, String> {
    let id = a.int("id")?;
    match (a.0["desktop"].is_null(), a.0["monitor"].is_null()) {
        (false, true) => Ok(Request::MoveToWorkspace { id, workspace: a.int("desktop")? as usize }),
        (true, false) => Ok(Request::MoveToOutput { id, output: a.text("monitor")?.trim().to_string() }),
        _ => Err("give desktop or monitor, one of them".into()),
    }
}

fn frame(a: &Args) -> Result<(u64, Frame), String> {
    let id = a.int("id")?;
    let n = |k| a.number(k).map(|v| v as f32);
    let frame = Frame { x: n("x")?, y: n("y")?, w: n("w")?, h: n("h")? };
    if !(frame.w >= 1.0 && frame.h >= 1.0) {
        return Err("w and h must be at least 1".into());
    }
    if !(frame.x.is_finite() && frame.y.is_finite() && frame.w.is_finite() && frame.h.is_finite()) {
        return Err("the frame must be finite numbers".into());
    }
    Ok((id, frame))
}

fn command(a: &Args) -> Result<String, String> {
    let command = a.text("command")?.trim().to_string();
    if command.is_empty() {
        return Err("command is empty".into());
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_frame_is_read_and_checked() {
        let (id, f) = frame(&Args(&json!({ "id": 7, "x": 10, "y": 20.5, "w": 800, "h": 600 }))).unwrap();
        assert_eq!((id, f.x, f.y, f.w, f.h), (7, 10.0, 20.5, 800.0, 600.0));
        assert!(frame(&Args(&json!({ "id": 7, "x": 0, "y": 0, "w": 0.5, "h": 600 }))).is_err());
        assert!(frame(&Args(&json!({ "id": 7, "x": 0, "y": 0, "w": 100 }))).is_err());
        assert!(frame(&Args(&json!({ "id": -1, "x": 0, "y": 0, "w": 100, "h": 100 }))).is_err());
    }

    #[test]
    fn a_window_moves_to_a_desktop_or_a_monitor() {
        assert_eq!(moving(&Args(&json!({ "id": 3, "desktop": 2 }))), Ok(Request::MoveToWorkspace { id: 3, workspace: 2 }));
        assert_eq!(moving(&Args(&json!({ "id": 3, "monitor": "DP-1" }))), Ok(Request::MoveToOutput { id: 3, output: "DP-1".into() }));
        assert!(moving(&Args(&json!({ "id": 3 }))).is_err());
        assert!(moving(&Args(&json!({ "id": 3, "desktop": 2, "monitor": "DP-1" }))).is_err());
    }

    #[test]
    fn an_empty_command_is_refused() {
        assert!(command(&Args(&json!({ "command": "  " }))).is_err());
        assert_eq!(command(&Args(&json!({ "command": " terminal " }))).unwrap(), "terminal");
        assert!(Desktop.call("run", &json!({})).unwrap().is_err());
    }

    #[test]
    fn other_names_are_not_mine() {
        assert!(Desktop.call("screenshot", &json!({})).is_none());
    }
}
