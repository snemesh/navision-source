// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One gesture as it plays: its schedule from `nova-motion`, how far it
//! got, and what the agent holds down right now (buttons, keys, the layout
//! it switched from), so that stopping it early lets everything go. Pure:
//! the compositor applies the actions ([`super::apply`]).

use super::keys::{self, CharKey};
use nova_motion::{Action, Step};
use smithay::input::keyboard::xkb;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// A schedule longer than this is refused: an hour of typing is not a gesture.
/// The planner's own number: it plans no further than just past it, so a
/// plan it cut short is one refused here, never one replayed in part.
const MAX_STEPS: usize = nova_motion::TOO_LONG;

pub struct Run {
    /// The control socket client that waits for the reply.
    pub client: u64,
    start: Instant,
    steps: Vec<Step>,
    next: usize,
    /// How each character of the text is typed, found before the first key.
    pub chars: HashMap<char, CharKey>,
    /// Evdev codes of the named keys of the schedule.
    pub named: HashMap<String, u32>,
    /// Mouse buttons down (evdev codes), in the order pressed.
    pub buttons: Vec<u32>,
    /// Keys down (evdev codes), in the order pressed.
    pub keys: Vec<u32>,
    /// The layout to go back to, once the agent switched to another.
    pub layout_back: Option<u32>,
    /// Fingers of a swipe are on the touchpad.
    pub swiping: bool,
    /// Real pointer motion seen since it started, logical pixels.
    nudged: f64,
    /// Typing text: the window that had the keyboard when it began
    /// ([`Run::typing_into`]); a key press after the keyboard went elsewhere stops it.
    into: Option<Option<nova_core::WindowId>>,
    /// Characters typed so far.
    typed: usize,
}

impl Run {
    /// Check that every key of `steps` can be pressed in `keymap` (its
    /// `active` layout first, `locked` modifiers as they are) before
    /// anything happens: a character no layout has fails the gesture.
    pub fn new(client: u64, steps: Vec<Step>, start: Instant, keymap: Option<(&xkb::Keymap, u32, xkb::ModMask)>) -> Result<Run, String> {
        if steps.len() > MAX_STEPS {
            return Err(format!("the gesture is too long ({} events, at most {MAX_STEPS}): split it", steps.len()));
        }
        let mut chars = HashMap::new();
        let mut named = HashMap::new();
        let mut missing = Vec::new();
        for step in &steps {
            match &step.action {
                Action::Char(c, true) if !chars.contains_key(c) => {
                    match keymap.and_then(|(km, active, locked)| keys::char_key(km, active, locked, *c)) {
                        Some(key) => {
                            chars.insert(*c, key);
                        }
                        None if !missing.contains(c) => missing.push(*c),
                        None => {}
                    }
                }
                Action::Key(name, true) if !named.contains_key(name) => match keys::named_key(name) {
                    Some(code) => {
                        named.insert(name.clone(), code);
                    }
                    None => return Err(format!("unknown key «{name}»: use names like ctrl, shift, alt, super, enter, tab, escape, backspace, delete, left, f5, a, 1")),
                },
                _ => {}
            }
        }
        if !missing.is_empty() {
            let list: String = missing.iter().map(|c| format!("«{c}» (U+{:04X})", *c as u32)).collect::<Vec<_>>().join(", ");
            return Err(format!("no keyboard layout of this computer types {list}; nothing was typed"));
        }
        let (buttons, keys) = (Vec::new(), Vec::new());
        Ok(Run { client, start, steps, next: 0, chars, named, buttons, keys, layout_back: None, swiping: false, nudged: 0.0, into: None, typed: 0 })
    }

    /// When the next action is due; `None` once all are done.
    pub fn next_at(&self) -> Option<Instant> {
        self.steps.get(self.next).map(|s| self.start + s.at)
    }

    /// The next action if it is due at `now`.
    pub fn take_due(&mut self, now: Instant) -> Option<Action> {
        let step = self.steps.get(self.next).filter(|s| self.start + s.at <= now)?;
        self.next += 1;
        Some(step.action.clone())
    }

    pub fn done(&self) -> bool {
        self.next >= self.steps.len()
    }

    /// Real pointer motion of `px`: whether the user has moved the mouse
    /// on purpose by now (more than a jitter of a few pixels).
    pub fn nudge(&mut self, px: f64) -> bool {
        self.nudged += px.abs();
        self.nudged > 3.0
    }

    /// Text typed into `window` (the one with the keyboard now): the
    /// keyboard is watched from here on ([`Run::strayed`]).
    pub fn typing_into(&mut self, window: Option<nova_core::WindowId>) {
        self.into = Some(window);
    }

    /// Why `action` must not go out with the keyboard at `focused` now: a
    /// key pressed while typing text into another window than the one it
    /// began in would land in the wrong place (a page's editor that took
    /// the focus late, a dialog that opened). Releases always go out.
    pub fn strayed(&self, action: &Action, focused: Option<nova_core::WindowId>) -> Option<Option<nova_core::WindowId>> {
        let press = matches!(action, Action::Char(_, true) | Action::Key(_, true));
        self.into.filter(|&began| press && began != focused)
    }

    /// `action` went out: count it if it typed a character.
    pub fn applied(&mut self, action: &Action) {
        if matches!(action, Action::Char(_, true)) {
            self.typed += 1;
        }
    }

    /// Characters typed so far.
    pub fn typed(&self) -> usize {
        self.typed
    }

    /// How long it has run.
    pub fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.start)
    }
}

/// Evdev code of a mouse button.
pub fn button_code(b: nova_motion::Button) -> u32 {
    match b {
        nova_motion::Button::Left => 0x110,
        nova_motion::Button::Right => 0x111,
        nova_motion::Button::Middle => 0x112,
    }
}

/// Note `code` going down or up in `held`; false for a release of
/// something not held (it is not sent).
pub fn track(held: &mut Vec<u32>, code: u32, down: bool) -> bool {
    if down {
        held.push(code);
        true
    } else if let Some(i) = held.iter().rposition(|&c| c == code) {
        held.remove(i);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_motion::{plan, Gesture, Point, Profile};

    fn keymap() -> xkb::Keymap {
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_names(&ctx, "", "", "us,ru", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).unwrap()
    }

    #[test]
    fn steps_come_due_in_time() {
        let t0 = Instant::now();
        let steps = plan(&Gesture::Keys { combo: "ctrl+s".into() }, Point::default(), &Profile::normal(), 1);
        let n = steps.len();
        let last = steps.last().unwrap().at;
        let km = keymap();
        let mut run = Run::new(1, steps, t0, Some((&km, 0, 0))).unwrap();
        assert_eq!(run.named.get("ctrl"), Some(&29));
        assert_eq!(run.next_at(), Some(t0), "the first key goes down at once");
        assert_eq!(run.take_due(t0), Some(Action::Key("ctrl".into(), true)));
        let mut taken = 1;
        while run.take_due(t0 + last).is_some() {
            taken += 1;
        }
        assert_eq!(taken, n);
        assert!(run.done() && run.next_at().is_none());
    }

    #[test]
    fn untypable_text_fails_before_anything() {
        let km = keymap();
        let steps = plan(&Gesture::Type { text: "ok 中文 ok中".into() }, Point::default(), &Profile::instant(), 1);
        let err = Run::new(1, steps, Instant::now(), Some((&km, 0, 0))).err().unwrap();
        assert!(err.contains("«中» (U+4E2D), «文» (U+6587)"), "{err}");
        let steps = plan(&Gesture::Type { text: "Привет, world!".into() }, Point::default(), &Profile::instant(), 1);
        let run = Run::new(1, steps, Instant::now(), Some((&km, 0, 0))).unwrap();
        assert_eq!(run.chars[&'П'].layout, 1);
        assert_eq!(run.chars[&'w'].layout, 0);
        let steps = plan(&Gesture::Keys { combo: "ctrl+hyper".into() }, Point::default(), &Profile::instant(), 1);
        assert!(Run::new(1, steps, Instant::now(), Some((&km, 0, 0))).is_err());
    }

    #[test]
    fn held_keys_and_jitter() {
        let mut held = Vec::new();
        assert!(track(&mut held, 42, true));
        assert!(track(&mut held, 30, true));
        assert!(!track(&mut held, 31, false), "never pressed");
        assert!(track(&mut held, 30, false));
        assert_eq!(held, [42]);
        let mut run = Run::new(1, Vec::new(), Instant::now(), None).unwrap();
        assert!(!run.nudge(1.0) && !run.nudge(-1.5), "a jitter is not the user");
        assert!(run.nudge(2.0));
        assert_eq!(button_code(nova_motion::Button::Right), 0x111);
    }

    #[test]
    fn typing_stops_when_the_keyboard_goes_to_another_window() {
        let (page, editor) = (Some(nova_core::WindowId(1)), Some(nova_core::WindowId(2)));
        let mut run = Run::new(1, Vec::new(), Instant::now(), None).unwrap();
        assert_eq!(run.strayed(&Action::Char('a', true), editor), None, "keys are not watched unless typing text");
        run.typing_into(page);
        assert_eq!(run.strayed(&Action::Char('a', true), page), None);
        assert_eq!(run.strayed(&Action::Char('a', true), editor), Some(page));
        assert_eq!(run.strayed(&Action::Key("enter".into(), true), None), Some(page));
        assert_eq!(run.strayed(&Action::Char('a', false), editor), None, "a release still goes out");
        run.applied(&Action::Char('a', true));
        run.applied(&Action::Char('a', false));
        assert_eq!(run.typed(), 1);
    }
}
