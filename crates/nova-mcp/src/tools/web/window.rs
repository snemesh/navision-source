// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The test browser's window on the desktop: which one it is — the first
//! window of the browser's process (or, unknown, of Chrome) to open after
//! it starts — and where it stands now: on top, under other windows, in the
//! dock or on a desktop not shown. The hands land on whatever is on top, so
//! `browser_open` brings the window to the front and `web_page` tells when
//! the user's windows have covered it since. The compositor is reached
//! through a [`Screen`]; the rules here are pure.

use crate::host::{connect, nova};
use nova_ipc::{Event, Frame, OutputInfo, Request, WindowInfo};
use std::time::{Duration, Instant};

/// How long opening waits for the browser's window once DevTools are open
/// (it opens about then): not seen by then, `browser_open` says to find it.
pub const WINDOW_WAIT: Duration = Duration::from_secs(10);

/// The desktop the browser's window is on.
pub trait Screen: Send + Sync {
    /// Windows that open from now on, as they open.
    fn watch(&self) -> Result<Box<dyn Arrivals>, String>;
    /// Every window, bottom to top, and the monitors.
    fn windows(&self) -> Result<(Vec<WindowInfo>, Vec<OutputInfo>), String>;
    /// Raise and focus window `id`.
    fn front(&self, id: u64) -> Result<(), String>;
}

/// Windows as they open.
pub trait Arrivals: Send {
    /// The next window to open within `limit`; `None` past it, and from
    /// then on.
    fn next(&mut self, limit: Duration) -> Option<WindowInfo>;
}

/// A desktop that shows nothing: tests, and a browser started off it.
pub struct Unseen;

impl Screen for Unseen {
    fn watch(&self) -> Result<Box<dyn Arrivals>, String> {
        Err("no desktop".into())
    }
    fn windows(&self) -> Result<(Vec<WindowInfo>, Vec<OutputInfo>), String> {
        Err("no desktop".into())
    }
    fn front(&self, _: u64) -> Result<(), String> {
        Err("no desktop".into())
    }
}

/// The desktop the tools act on, through its control socket.
pub struct Nova;

impl Screen for Nova {
    fn watch(&self) -> Result<Box<dyn Arrivals>, String> {
        let mut c = connect()?;
        c.act(&Request::Subscribe).map_err(nova)?;
        Ok(Box::new(Events(Some(c))))
    }

    fn windows(&self) -> Result<(Vec<WindowInfo>, Vec<OutputInfo>), String> {
        let mut c = connect()?;
        Ok((c.windows().map_err(nova)?, c.outputs().map_err(nova)?))
    }

    fn front(&self, id: u64) -> Result<(), String> {
        connect()?.act(&Request::Focus { id }).map_err(nova)
    }
}

/// A subscription; dropped at the first wait that comes back empty.
struct Events(Option<nova_ipc::Client>);

impl Arrivals for Events {
    fn next(&mut self, limit: Duration) -> Option<WindowInfo> {
        let deadline = Instant::now() + limit;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.0.as_mut()?.next_event_within(left) {
                Ok(Some(Event::WindowOpened { window })) => return Some(window),
                Ok(Some(_)) if !left.is_zero() => continue,
                _ => {
                    self.0 = None;
                    return None;
                }
            }
        }
    }
}

/// Whether `w` is the browser's: its process `pid` when both are known,
/// else Chrome's or Chromium's app id.
pub fn ours(w: &WindowInfo, pid: Option<u32>) -> bool {
    match (pid, w.pid) {
        (Some(p), Some(q)) => p == q,
        _ => {
            let app = w.app_id.to_ascii_lowercase();
            app.contains("chrome") || app.contains("chromium")
        }
    }
}

/// The first of the browser's windows to arrive by `deadline`.
pub fn first(arrivals: &mut dyn Arrivals, pid: Option<u32>, deadline: Instant) -> Option<u64> {
    loop {
        let left = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
        let w = arrivals.next(left)?;
        if ours(&w, pid) {
            return Some(w.id);
        }
    }
}

/// Where a window stands for the hands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// Nothing over it: the hands reach all of it.
    OnTop,
    /// Under these windows (top first), each `«title» (app)`.
    Covered(Vec<String>),
    /// In the dock.
    Minimized,
    /// On a desktop its monitor does not show now.
    Hidden { workspace: usize },
    /// Closed.
    Gone,
}

/// Where window `id` stands among `windows` (bottom to top) on `outputs`.
pub fn standing(id: u64, windows: &[WindowInfo], outputs: &[OutputInfo]) -> Standing {
    let Some(i) = windows.iter().position(|w| w.id == id) else { return Standing::Gone };
    let w = &windows[i];
    if w.minimized {
        return Standing::Minimized;
    }
    // 0: a compositor too old to tell.
    let shown = outputs.iter().find(|o| o.name == w.output).map(|o| o.workspace).filter(|&s| s != 0);
    if shown.is_some_and(|s| s != w.workspace) {
        return Standing::Hidden { workspace: w.workspace };
    }
    let over: Vec<String> = windows[i + 1..]
        .iter()
        .rev()
        .filter(|o| o.output == w.output && o.workspace == w.workspace && !o.minimized && overlap(&o.frame, &w.frame))
        .map(|o| format!("«{}» ({})", short(&o.title), o.app_id))
        .collect();
    if over.is_empty() {
        Standing::OnTop
    } else {
        Standing::Covered(over)
    }
}

impl Standing {
    /// For the model: where window `id` is and what brings it back.
    pub fn say(&self, id: u64) -> String {
        match self {
            Standing::OnTop => format!("Its window {id} is on top: the hands reach it."),
            Standing::Covered(over) => format!("Its window {id} is under {}: focus_window {id} brings it up before you use the hands on it.", over.join(", ")),
            Standing::Minimized => format!("Its window {id} is in the dock: focus_window {id} brings it back."),
            Standing::Hidden { workspace } => format!("Its window {id} is on desktop {workspace}, which is not shown: focus_window {id} shows it."),
            Standing::Gone => format!("Its window {id} is closed."),
        }
    }
}

fn overlap(a: &Frame, b: &Frame) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// A title cut to fit a line.
fn short(title: &str) -> String {
    const MAX: usize = 60;
    if title.chars().count() <= MAX {
        title.to_string()
    } else {
        format!("{}…", title.chars().take(MAX - 1).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn window(id: u64, app: &str, pid: Option<u32>, frame: (f32, f32, f32, f32)) -> WindowInfo {
        WindowInfo {
            id,
            title: format!("w{id}"),
            app_id: app.into(),
            workspace: 1,
            frame: Frame { x: frame.0, y: frame.1, w: frame.2, h: frame.3 },
            focused: false,
            maximized: false,
            fullscreen: false,
            minimized: false,
            builtin: false,
            output: "HDMI-A-1".into(),
            content: None,
            surface: None,
            pid,
            over_tiles: false,
            tabs: Vec::new(),
            drawn: true,
        }
    }

    fn output(workspace: usize) -> OutputInfo {
        serde_json::from_value(serde_json::json!({
            "name": "HDMI-A-1", "width": 2560.0, "height": 1440.0, "scale": 1.0, "refresh_mhz": 60000,
            "work_area": { "x": 0.0, "y": 0.0, "w": 2560.0, "h": 1440.0 }, "x": 0.0, "y": 0.0, "active": true, "workspace": workspace
        }))
        .unwrap()
    }

    /// Windows that arrive one by one, then nothing.
    struct Queue(VecDeque<WindowInfo>);

    impl Arrivals for Queue {
        fn next(&mut self, _: Duration) -> Option<WindowInfo> {
            self.0.pop_front()
        }
    }

    #[test]
    fn the_browsers_window_is_known_by_its_process() {
        let soon = Instant::now() + Duration::from_secs(5);
        // The user's own Chrome opens first: a different process.
        let mut q = Queue([window(3, "foot", Some(7), (0.0, 0.0, 1.0, 1.0)), window(4, "google-chrome", Some(8), (0.0, 0.0, 1.0, 1.0)), window(5, "google-chrome", Some(9), (0.0, 0.0, 1.0, 1.0))].into());
        assert_eq!(first(&mut q, Some(9), soon), Some(5));
        // Process unknown: the first Chrome or Chromium window.
        let mut q = Queue([window(3, "foot", None, (0.0, 0.0, 1.0, 1.0)), window(6, "chromium-browser", None, (0.0, 0.0, 1.0, 1.0))].into());
        assert_eq!(first(&mut q, Some(9), soon), Some(6));
        let mut q = Queue([window(3, "foot", Some(7), (0.0, 0.0, 1.0, 1.0))].into());
        assert_eq!(first(&mut q, Some(9), soon), None, "none of its windows came");
        let mut q = Queue([window(5, "google-chrome", Some(9), (0.0, 0.0, 1.0, 1.0))].into());
        assert_eq!(first(&mut q, Some(9), Instant::now()), None, "past the deadline nothing is waited for");
    }

    #[test]
    fn standing_tells_what_covers_it() {
        let browser = window(18, "google-chrome", None, (984.0, 140.0, 1522.0, 841.0));
        let brain = window(19, "nova-brain", None, (679.0, 436.0, 1522.0, 841.0));
        let beside = window(20, "foot", None, (0.0, 0.0, 500.0, 100.0));
        let mut other_desk = window(21, "foot", None, (984.0, 140.0, 100.0, 100.0));
        other_desk.workspace = 2;
        let mut docked = window(22, "foot", None, (984.0, 140.0, 100.0, 100.0));
        docked.minimized = true;
        let all = [browser.clone(), brain, beside, other_desk, docked];
        assert_eq!(standing(18, &all, &[output(1)]), Standing::Covered(vec!["«w19» (nova-brain)".into()]));
        assert_eq!(standing(19, &all, &[output(1)]), Standing::OnTop, "a window beside, on another desk or in the dock covers nothing");
        assert_eq!(standing(18, &all, &[output(2)]), Standing::Hidden { workspace: 1 });
        assert_eq!(standing(18, &all, &[output(0)]), Standing::Covered(vec!["«w19» (nova-brain)".into()]), "an old compositor that does not say");
        assert_eq!(standing(22, &all, &[output(1)]), Standing::Minimized);
        assert_eq!(standing(9, &all, &[output(1)]), Standing::Gone);
        // Below a window: nothing under it counts.
        assert_eq!(standing(18, &[window(1, "foot", None, (984.0, 140.0, 10.0, 10.0)), browser], &[output(1)]), Standing::OnTop);
    }

    #[test]
    fn the_agent_is_told_how_to_get_it_back() {
        let said = Standing::Covered(vec!["«Помощник» (nova-brain)".into(), "«Claude» (com.anthropic.Claude)".into()]).say(18);
        assert_eq!(said, "Its window 18 is under «Помощник» (nova-brain), «Claude» (com.anthropic.Claude): focus_window 18 brings it up before you use the hands on it.");
        assert!(Standing::Minimized.say(3).contains("focus_window 3"));
        assert!(Standing::Hidden { workspace: 2 }.say(3).contains("desktop 2"));
        assert_eq!(short(&"я".repeat(80)).chars().count(), 60);
    }
}
