// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The list of pinned windows as data: what is pinned, in the bar's order,
//! and which open window each pin stands for now. A pin outlives its
//! window: it waits, pale, for a window of its app on its desktop to bind
//! to again, or starts the program itself when clicked.

use nova_core::WindowId;
use serde::{Deserialize, Serialize};

/// Pins the bar holds at most: one per digit of Super+1…9.
pub const MAX: usize = 9;

/// A pinned window, as kept on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    /// The Wayland app id of its window.
    pub app_id: String,
    /// The desktop (index) it belongs to: where it is shown, and where its
    /// program starts again.
    pub desk: usize,
    /// What the pin is called while no window names it.
    #[serde(default)]
    pub name: String,
    /// How to start its program when its window is gone.
    #[serde(default)]
    pub start: Start,
}

/// How a pinned program is started again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    /// It cannot be: the click only goes to its desktop.
    #[default]
    Unknown,
    /// One of NovaOS's commands (`claude`, `terminal`, `browser`): each
    /// desktop has its own Claude profile and terminals.
    Command(String),
    /// The command line its process ran.
    Argv(Vec<String>),
}

/// The pins, and the window each stands for while it is open.
#[derive(Debug, Default)]
pub struct Book {
    pins: Vec<Pin>,
    windows: Vec<Option<WindowId>>,
}

impl Book {
    /// Pins read from disk, none bound yet (at most [`MAX`]).
    pub fn new(mut pins: Vec<Pin>) -> Self {
        pins.truncate(MAX);
        let windows = vec![None; pins.len()];
        Self { pins, windows }
    }

    pub fn pins(&self) -> &[Pin] {
        &self.pins
    }

    /// The open window pin `i` stands for.
    pub fn window(&self, i: usize) -> Option<WindowId> {
        self.windows.get(i).copied().flatten()
    }

    /// The pin of window `id`.
    pub fn of(&self, id: WindowId) -> Option<usize> {
        self.windows.iter().position(|w| *w == Some(id))
    }

    /// Pins window `id` as `pin`, at the end. A window pinned already keeps
    /// its place; a pale pin of the same app and desktop takes it. `None`
    /// when the bar is full.
    pub fn pin(&mut self, id: WindowId, pin: Pin) -> Option<usize> {
        if let Some(i) = self.of(id) {
            return Some(i);
        }
        if let Some(i) = self.waiting(&pin.app_id, pin.desk) {
            self.windows[i] = Some(id);
            self.pins[i] = pin;
            return Some(i);
        }
        if self.pins.len() >= MAX {
            return None;
        }
        self.pins.push(pin);
        self.windows.push(Some(id));
        Some(self.pins.len() - 1)
    }

    /// Takes pin `i` away.
    pub fn unpin(&mut self, i: usize) -> Option<Pin> {
        if i >= self.pins.len() {
            return None;
        }
        self.windows.remove(i);
        Some(self.pins.remove(i))
    }

    /// Pin `i` one place to the left; false when it is first already.
    pub fn move_left(&mut self, i: usize) -> bool {
        if i == 0 || i >= self.pins.len() {
            return false;
        }
        self.pins.swap(i - 1, i);
        self.windows.swap(i - 1, i);
        true
    }

    /// Window `id` of `app_id` showed on desktop `desk`: the first pale pin
    /// of that app and desktop stands for it. Returns the pin.
    pub fn opened(&mut self, id: WindowId, app_id: &str, desk: usize) -> Option<usize> {
        if self.of(id).is_some() {
            return None;
        }
        let i = self.waiting(app_id, desk)?;
        self.windows[i] = Some(id);
        Some(i)
    }

    /// Window `id` closed on desktop `desk`: its pin goes pale there. True
    /// when what is kept changed (the window had moved to another desktop).
    pub fn closed(&mut self, id: WindowId, desk: Option<usize>) -> bool {
        let Some(i) = self.of(id) else { return false };
        self.windows[i] = None;
        match desk {
            Some(desk) if desk != self.pins[i].desk => {
                self.pins[i].desk = desk;
                true
            }
            _ => false,
        }
    }

    /// A pale pin of `app_id` on `desk`.
    fn waiting(&self, app_id: &str, desk: usize) -> Option<usize> {
        (0..self.pins.len()).find(|&i| self.windows[i].is_none() && self.pins[i].app_id == app_id && self.pins[i].desk == desk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(app_id: &str, desk: usize) -> Pin {
        Pin { app_id: app_id.into(), desk, name: app_id.into(), start: Start::Unknown }
    }

    #[test]
    fn a_window_is_pinned_once_and_the_bar_has_room_for_nine() {
        let mut book = Book::default();
        assert_eq!(book.pin(WindowId(1), pin("claude", 0)), Some(0));
        assert_eq!(book.pin(WindowId(1), pin("claude", 0)), Some(0), "pinned already");
        for n in 2..=9 {
            assert_eq!(book.pin(WindowId(n), pin("x", n as usize)), Some(n as usize - 1));
        }
        assert_eq!(book.pin(WindowId(10), pin("y", 0)), None, "full");
        assert_eq!(book.of(WindowId(9)), Some(8));
    }

    #[test]
    fn a_pin_waits_for_a_window_of_its_app_on_its_desktop() {
        let mut book = Book::new(vec![pin("claude", 0), pin("claude", 2)]);
        assert_eq!(book.window(0), None, "read from disk: pale");
        assert_eq!(book.opened(WindowId(5), "claude", 2), Some(1));
        assert_eq!(book.opened(WindowId(6), "claude", 1), None, "no pin there");
        assert_eq!(book.opened(WindowId(7), "files", 0), None, "another app");
        assert_eq!(book.window(1), Some(WindowId(5)));
        assert!(!book.closed(WindowId(5), Some(2)));
        assert_eq!(book.window(1), None);
        assert!(!book.closed(WindowId(9), None) && book.pins().len() == 2, "an unpinned window changes nothing");
    }

    #[test]
    fn a_window_moved_away_takes_its_pin_along_when_it_closes() {
        let mut book = Book::default();
        book.pin(WindowId(1), pin("files", 0));
        assert!(book.closed(WindowId(1), Some(3)), "the desktop changed: kept anew");
        assert_eq!(book.pins()[0].desk, 3);
        assert_eq!(book.pin(WindowId(2), pin("files", 3)), Some(0), "pinning it again fills the pale pin");
        assert_eq!(book.pins().len(), 1);
    }

    #[test]
    fn pins_move_left_and_go() {
        let mut book = Book::default();
        book.pin(WindowId(1), pin("a", 0));
        book.pin(WindowId(2), pin("b", 0));
        assert!(!book.move_left(0) && !book.move_left(5));
        assert!(book.move_left(1));
        assert_eq!((book.pins()[0].app_id.as_str(), book.window(0)), ("b", Some(WindowId(2))));
        assert_eq!(book.unpin(0).map(|p| p.app_id), Some("b".into()));
        assert_eq!((book.pins().len(), book.of(WindowId(1))), (1, Some(0)));
        assert_eq!(book.unpin(3), None);
    }

    #[test]
    fn what_is_kept_reads_back() {
        let pins = vec![Pin { app_id: "claude".into(), desk: 1, name: "Claude".into(), start: Start::Command("claude".into()) }, Pin { start: Start::Argv(vec!["telegram".into()]), ..pin("tg", 0) }];
        let text = serde_json::to_string(&pins).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Pin>>(&text).unwrap(), pins);
        let old: Vec<Pin> = serde_json::from_str(r#"[{"app_id":"x","desk":0,"later":1}]"#).unwrap();
        assert_eq!(old[0].start, Start::Unknown, "missing fields default, unknown ones are ignored");
    }
}
