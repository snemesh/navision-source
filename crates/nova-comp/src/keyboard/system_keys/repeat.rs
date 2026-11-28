// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A level key held down repeats, as on macOS: after a pause, a step at
//! every tick until the key goes up. One timer, and only while a key is
//! held; a release never seen (a console switch) ends it after a while.

use super::SystemKey;
use crate::state::NovaState;
use smithay::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    RegistrationToken,
};
use std::time::Duration;

/// The pause before the first repeat, then the time between repeats.
const DELAY: Duration = Duration::from_millis(400);
const EVERY: Duration = Duration::from_millis(80);
/// Enough to run a level from one end to the other twice over.
const MOST: u32 = 40;

/// The level key held down.
pub struct Repeat {
    evdev: u32,
    token: RegistrationToken,
}

impl NovaState {
    /// `key` went down as `evdev`: it repeats while held.
    pub(super) fn repeat_start(&mut self, key: SystemKey, evdev: u32, fine: bool) {
        self.repeat_stop();
        let mut left = MOST;
        let timer = self.loop_handle.insert_source(Timer::from_duration(DELAY), move |_, _, state| {
            state.system_key_step(key, fine);
            left -= 1;
            if left == 0 {
                state.input.set_repeat(None);
                return TimeoutAction::Drop;
            }
            TimeoutAction::ToDuration(EVERY)
        });
        match timer {
            Ok(token) => {
                self.input.set_repeat(Some(Repeat { evdev, token }));
            }
            Err(err) => tracing::warn!(error = %err.error, "cannot repeat a held key"),
        }
    }

    /// A key went up: the level key's repeat ends with it.
    pub fn system_key_up(&mut self, evdev: u32) {
        if self.input.repeat().is_some_and(|r| r.evdev == evdev) {
            self.repeat_stop();
        }
    }

    fn repeat_stop(&mut self) {
        if let Some(r) = self.input.set_repeat(None) {
            self.loop_handle.remove(r.token);
        }
    }
}
