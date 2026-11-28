// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's actions on the seat, through the paths real devices take:
//! the pointer moves with [`NovaState::pointer_moved`] (kept on the
//! outputs, grabs and window moves included), buttons go through
//! [`NovaState::pointer_button`] (focus, shell chrome, the screenshot
//! picker), the wheel is an axis frame as a mouse sends it, and keys enter
//! xkb and the shortcuts through [`NovaState::key`] — after the steps
//! that only belong to physical keyboards: no ISO key swap, no dictation
//! key or its capture in Settings, no macOS ⌘ translation. So an agent's
//! `ctrl+c` is Ctrl+C on every keyboard, and no agent key ever starts a
//! dictation. The screenshot picker takes them first, as it takes a
//! keyboard's ([`NovaState::shot_takes_key`]).

use super::run::{button_code, track, Run};
use crate::{input::wheel::WheelEvent, state::NovaState};
use nova_motion::Action;
use smithay::{
    backend::input::{AxisSource, ButtonState, KeyState},
    input::keyboard::Keycode,
    utils::{Logical, Point},
};

/// Pixels per wheel notch, as `nova-motion` and the input path count them.
const NOTCH_PX: f64 = 15.0;

impl NovaState {
    /// Milliseconds for the events the agent sends, on the clock the
    /// virtual pointer uses.
    fn agent_time(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    /// Do one action of `run`.
    pub(super) fn agent_apply(&mut self, run: &mut Run, action: Action) {
        let time = self.agent_time();
        match action {
            Action::Move(p) => {
                let pos = self.wm.clamp_to_output(Point::<f64, Logical>::from((p.x, p.y)));
                self.pointer_moved(pos, time);
            }
            Action::Press(b) | Action::Release(b) => {
                let down = matches!(action, Action::Press(_));
                let code = button_code(b);
                if track(&mut run.buttons, code, down) {
                    self.pointer_button(code, if down { ButtonState::Pressed } else { ButtonState::Released }, time);
                }
            }
            Action::Scroll { dx, dy, discrete } => self.agent_scroll(dx, dy, discrete, time),
            Action::Char(c, down) => {
                let Some(key) = run.chars.get(&c).cloned() else { return };
                if down {
                    let active = self.active_layout();
                    if key.layout != active {
                        // As a person switches the layout first (the badge
                        // shows it), and back once the text is typed.
                        run.layout_back.get_or_insert(active);
                        self.set_layout(key.layout as usize);
                    }
                    for m in &key.mods {
                        self.agent_key(run, *m, true, time);
                    }
                    self.agent_key(run, key.code, true, time);
                } else {
                    self.agent_key(run, key.code, false, time);
                    for m in key.mods.iter().rev() {
                        self.agent_key(run, *m, false, time);
                    }
                }
            }
            // Fingers on a touchpad: the same way libinput's swipe goes.
            Action::SwipeBegin { fingers } => {
                run.swiping = true;
                self.desk_swipe_begin(fingers);
            }
            Action::SwipeUpdate { dx, dy } => self.desk_swipe_update(dx, dy, time),
            Action::SwipeEnd { cancelled } => {
                run.swiping = false;
                self.desk_swipe_end(cancelled);
            }
            Action::Key(name, down) => {
                if let Some(code) = run.named.get(&name).copied().or_else(|| super::keys::named_key(&name)) {
                    self.agent_key(run, code, down, time);
                }
            }
        }
    }

    /// One key down or up; a release of a key the agent does not hold is
    /// dropped.
    fn agent_key(&mut self, run: &mut Run, code: u32, down: bool, time: u32) {
        // The agent's text is not the user's typing: the switcher starts over.
        self.autolayout.reset();
        if !down {
            // A held level key stops repeating.
            self.system_key_up(code);
        }
        if track(&mut run.keys, code, down) && !self.shot_takes_key(code, down) {
            self.key(Keycode::new(code + 8), if down { KeyState::Pressed } else { KeyState::Released }, time);
        }
    }

    /// A wheel turn (`discrete` notches) or a smooth scroll of `dx`/`dy`
    /// pixels, to the client under the pointer. Positive `dy` scrolls
    /// down, as a wheel turned towards the user without natural scrolling:
    /// the agent asks for a direction, not for the user's preference.
    fn agent_scroll(&mut self, dx: f64, dy: f64, discrete: Option<(i32, i32)>, time: u32) {
        let source = if discrete.is_some() { AxisSource::Wheel } else { AxisSource::Continuous };
        let notches = discrete.unwrap_or_default();
        let value = |value: f64, notch: i32| if value == 0.0 && notch != 0 { notch as f64 * NOTCH_PX } else { value };
        let v120 = |notch: i32| (discrete.is_some() && notch != 0).then_some(notch * 120);
        self.wheel(WheelEvent {
            source,
            time,
            value: [value(dx, notches.0), value(dy, notches.1)],
            v120: [v120(notches.0), v120(notches.1)],
            stop: [false; 2],
            inverted: false,
        });
    }

    /// Let go of whatever the agent holds, and put the layout back.
    pub(super) fn agent_release_all(&mut self, run: &mut Run) {
        let time = self.agent_time();
        while let Some(code) = run.keys.pop() {
            if !self.shot_takes_key(code, false) {
                self.key(Keycode::new(code + 8), KeyState::Released, time);
            }
        }
        while let Some(code) = run.buttons.pop() {
            self.pointer_button(code, ButtonState::Released, time);
        }
        // Fingers stopped mid-swipe lift as libinput's do when it gives one up.
        if std::mem::take(&mut run.swiping) {
            self.desk_swipe_end(true);
        }
        if let Some(layout) = run.layout_back.take() {
            self.set_layout(layout as usize);
        }
    }

    /// The layout xkb has in effect.
    pub(super) fn active_layout(&mut self) -> u32 {
        let Some(keyboard) = self.seat.get_keyboard() else { return 0 };
        keyboard.with_xkb_state(self, |ctx| ctx.xkb().lock().map(|x| x.active_layout().0).unwrap_or(0))
    }
}
