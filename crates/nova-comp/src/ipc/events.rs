// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Events for subscribers, found by comparing the state after a dispatch
//! with what they were last told. One place sees every change, whether it
//! came from input, an app or the socket, and the compositor needs no hook
//! where windows open, close or get their titles.

use nova_ipc::{Event, WindowInfo};
use std::collections::BTreeMap;

/// A window as it is now.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    pub id: u64,
    pub title: &'a str,
    /// From 1, as in the protocol.
    pub workspace: usize,
    /// An app's window is announced once it has committed its first state:
    /// by then it has its title and app id.
    pub ready: bool,
}

/// What subscribers were last told.
#[derive(Debug, Default)]
pub struct Announced {
    windows: BTreeMap<u64, Shown>,
    focus: Option<u64>,
    workspace: usize,
}

#[derive(Debug)]
struct Shown {
    title: String,
    workspace: usize,
}

impl Announced {
    pub fn knows(&self, id: u64) -> bool {
        self.windows.contains_key(&id)
    }

    /// The events that bring subscribers from what they were told to
    /// `windows`, `focus` and the active `workspace`, in the order a
    /// subscriber can follow: a window opens before it gets focus, a
    /// workspace is switched before focus lands on it. `info` describes a
    /// window that opens.
    pub fn update(&mut self, windows: &[Seen], focus: Option<u64>, workspace: usize, info: impl Fn(u64) -> Option<WindowInfo>) -> Vec<Event> {
        let mut events = Vec::new();
        let gone: Vec<u64> = self.windows.keys().filter(|id| !windows.iter().any(|w| w.id == **id)).copied().collect();
        for id in gone {
            self.windows.remove(&id);
            events.push(Event::WindowClosed { id });
        }
        for w in windows {
            match self.windows.get_mut(&w.id) {
                None if w.ready => {
                    if let Some(window) = info(w.id) {
                        self.windows.insert(w.id, Shown { title: w.title.to_owned(), workspace: w.workspace });
                        events.push(Event::WindowOpened { window });
                    }
                }
                None => {}
                Some(shown) => {
                    if shown.title != w.title {
                        shown.title = w.title.to_owned();
                        events.push(Event::WindowTitleChanged { id: w.id, title: shown.title.clone() });
                    }
                    if shown.workspace != w.workspace {
                        shown.workspace = w.workspace;
                        events.push(Event::WindowMoved { id: w.id, workspace: w.workspace });
                    }
                }
            }
        }
        if workspace != self.workspace {
            self.workspace = workspace;
            events.push(Event::WorkspaceSwitched { workspace });
        }
        // Focus on a window not announced yet waits for its opening.
        if focus != self.focus && focus.is_none_or(|id| self.knows(id)) {
            self.focus = focus;
            events.push(Event::WindowFocused { id: focus });
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_ipc::Frame;

    fn info(id: u64) -> Option<WindowInfo> {
        Some(WindowInfo {
            id,
            title: format!("t{id}"),
            app_id: "foot".into(),
            workspace: 1,
            frame: Frame { x: 0.0, y: 0.0, w: 10.0, h: 10.0 },
            focused: false,
            maximized: false,
            fullscreen: false,
            minimized: false,
            builtin: false,
            output: String::new(),
            content: None,
            surface: None,
            pid: None,
            over_tiles: false,
            tabs: Vec::new(),
            drawn: true,
        })
    }

    fn seen(id: u64, title: &str, workspace: usize) -> Seen<'_> {
        Seen { id, title, workspace, ready: true }
    }

    fn kinds(events: &[Event]) -> Vec<String> {
        events.iter().map(|e| serde_json::to_value(e).unwrap()["type"].as_str().unwrap().to_owned()).collect()
    }

    /// A first subscriber starts from the state as it is.
    fn baseline(windows: &[Seen], focus: Option<u64>) -> Announced {
        let mut a = Announced::default();
        a.update(windows, focus, 1, info);
        a
    }

    #[test]
    fn an_app_window_opens_once_ready_then_gets_focus() {
        let mut a = baseline(&[], None);
        let mut w = Seen { id: 1, title: "", workspace: 1, ready: false };
        assert!(a.update(&[w], Some(1), 1, info).is_empty(), "no first commit yet: nothing to say");
        w = Seen { title: "~", ready: true, ..w };
        let events = a.update(&[w], Some(1), 1, info);
        assert_eq!(kinds(&events), ["window_opened", "window_focused"]);
        assert_eq!(events[1], Event::WindowFocused { id: Some(1) });
        assert!(a.update(&[seen(1, "~", 1)], Some(1), 1, info).is_empty(), "nothing changed");
    }

    #[test]
    fn titles_moves_and_closes() {
        let mut a = baseline(&[seen(1, "a", 1), seen(2, "b", 1)], Some(2));
        let events = a.update(&[seen(1, "a", 1), seen(2, "vim", 2)], Some(1), 1, info);
        assert_eq!(
            events,
            [
                Event::WindowTitleChanged { id: 2, title: "vim".into() },
                Event::WindowMoved { id: 2, workspace: 2 },
                Event::WindowFocused { id: Some(1) },
            ]
        );
        let events = a.update(&[seen(2, "vim", 2)], None, 1, info);
        assert_eq!(events, [Event::WindowClosed { id: 1 }, Event::WindowFocused { id: None }]);
    }

    #[test]
    fn switching_workspace_comes_before_its_focus() {
        let mut a = baseline(&[seen(1, "a", 1), seen(2, "b", 2)], Some(1));
        let events = a.update(&[seen(1, "a", 1), seen(2, "b", 2)], Some(2), 2, info);
        assert_eq!(events, [Event::WorkspaceSwitched { workspace: 2 }, Event::WindowFocused { id: Some(2) }]);
    }

    #[test]
    fn a_window_that_comes_and_goes_unseen_is_never_mentioned() {
        let mut a = baseline(&[seen(1, "a", 1)], Some(1));
        let fresh = Seen { id: 2, title: "", workspace: 1, ready: false };
        assert!(a.update(&[seen(1, "a", 1), fresh], Some(2), 1, info).is_empty());
        let events = a.update(&[seen(1, "a", 1)], Some(1), 1, info);
        assert!(events.is_empty(), "{events:?}");
    }
}
