// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the keys of `type_text` and `press_keys` go, before any is
//! pressed: the window they are meant for is waited for until it has the
//! keyboard (a click's focus lands a frame or two after the click, a
//! dialog opens later still), and the same text is not typed twice in a
//! row into one window unless the agent says it means it.
//!
//! Both were misses seen on 16.11: keys typed right after a click went to
//! the window that had the keyboard a moment before (lost), and an agent
//! that did not trust a reply typed its message again (doubled).

use crate::host::{connect, nova};
use nova_ipc::{Event, Request, WindowInfo};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// How long the keys wait for their window to take the keyboard. A click
/// focuses within a frame or two; an app raising a window or opening a
/// dialog on a busy machine takes a second or two. Past it nothing is typed
/// and the reply says where the keyboard is: waiting less loses nothing.
const FOCUS_WAIT: Duration = Duration::from_secs(3);

/// How long the same text typed again into the same window is taken for a
/// blind retry: a reply mistrusted, a call repeated after an error; such
/// retries come within seconds. An agent that means it says `again`.
const REPEAT_WINDOW: Duration = Duration::from_secs(120);

/// Texts this short are typed again freely: Enter, «y», a digit — keys an
/// agent presses again and again on purpose.
const SHORT: usize = 3;

/// The window with the keyboard now, if any.
pub fn focused() -> Result<Option<WindowInfo>, String> {
    Ok(connect()?.windows().map_err(nova)?.into_iter().find(|w| w.focused))
}

/// Wait, at most [`FOCUS_WAIT`], for window `want` to have the keyboard:
/// woken by the compositor's focus events, not by looking again and again.
pub fn wait_for(want: u64) -> Result<(), String> {
    let mut c = connect()?;
    // Subscribed before looking: a focus that comes between is not missed.
    c.act(&Request::Subscribe).map_err(nova)?;
    let now = c.windows().map_err(nova)?.into_iter().find(|w| w.focused);
    if now.as_ref().is_some_and(|w| w.id == want) {
        return Ok(());
    }
    let deadline = Instant::now() + FOCUS_WAIT;
    while let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        match c.next_event_within(left).map_err(nova)? {
            Some(Event::WindowFocused { id: Some(id) }) if id == want => return Ok(()),
            Some(_) => {}
            None => break,
        }
    }
    let waited = FOCUS_WAIT.as_secs();
    Err(match focused()? {
        Some(w) => format!(
            "nothing was typed: after {waited} s the keyboard is still in window {} «{}» ({}), not window {want}. \
             Click the field in window {want} (or focus_window), then try again",
            w.id, w.title, w.app_id
        ),
        None => format!("nothing was typed: after {waited} s no window has the keyboard, not window {want}. Click the field first"),
    })
}

/// What was last typed whole, and where.
#[derive(Debug, Clone, PartialEq)]
struct Typed {
    text: String,
    window: Option<u64>,
    at: Instant,
}

/// The last text typed whole by this `nova-mcp`.
#[derive(Default)]
pub struct Memory(Mutex<Option<Typed>>);

impl Memory {
    /// Refuse `text` into `window` when it is what was just typed there,
    /// unless `again`.
    pub fn check(&self, text: &str, window: Option<&WindowInfo>, again: bool, now: Instant) -> Result<(), String> {
        let last = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match last.as_ref() {
            Some(t) if !again && repeats(t, text, window.map(|w| w.id), now) => {
                let ago = now.saturating_duration_since(t.at).as_secs();
                let place = window.map_or("the same place".to_string(), |w| format!("window {} «{}»", w.id, w.title));
                Err(format!(
                    "nothing was typed: this exact text was typed whole into {place} {ago} s ago, and typing it again would put it there twice. \
                     Look first (screenshot or ui_focused); if it is really not there, call type_text again with again: true"
                ))
            }
            _ => Ok(()),
        }
    }

    /// `text` was typed whole into `window`.
    pub fn typed(&self, text: &str, window: Option<u64>, now: Instant) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Typed { text: text.into(), window, at: now });
    }

    /// Typing stopped half way or failed: what it left is not a whole text.
    pub fn forget(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn repeats(last: &Typed, text: &str, window: Option<u64>, now: Instant) -> bool {
    text.chars().count() > SHORT && last.text == text && last.window == window && now.saturating_duration_since(last.at) < REPEAT_WINDOW
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64) -> WindowInfo {
        serde_json::from_value(serde_json::json!({"id": id, "title": "Saved Messages", "app_id": "org.telegram.desktop", "workspace": 1, "frame": {"x": 0, "y": 0, "w": 10, "h": 10}, "focused": true, "maximized": false, "builtin": false})).unwrap()
    }

    /// A message typed into a chat is not typed into it a second time by
    /// a blind retry; on purpose, or elsewhere, or later, it is.
    #[test]
    fn the_same_text_is_not_typed_twice_unasked() {
        let (m, t0, chat) = (Memory::default(), Instant::now(), window(33));
        let text = "Привет, созвонимся завтра?";
        assert!(m.check(text, Some(&chat), false, t0).is_ok(), "nothing typed yet");
        m.typed(text, Some(33), t0);
        let err = m.check(text, Some(&chat), false, t0 + Duration::from_secs(5)).unwrap_err();
        assert!(err.contains("twice") && err.contains("again: true") && err.contains("window 33"), "{err}");
        assert!(m.check(text, Some(&chat), true, t0 + Duration::from_secs(5)).is_ok(), "again: true");
        assert!(m.check(text, Some(&window(34)), false, t0).is_ok(), "another window");
        assert!(m.check("другой текст", Some(&chat), false, t0).is_ok());
        assert!(m.check(text, Some(&chat), false, t0 + REPEAT_WINDOW).is_ok(), "long after");
        m.typed("\n", Some(33), t0);
        assert!(m.check("\n", Some(&chat), false, t0).is_ok(), "Enter again is fine");
        m.typed(text, Some(33), t0);
        m.forget();
        assert!(m.check(text, Some(&chat), false, t0).is_ok(), "typing that stopped half way may be finished");
    }
}
