// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A key of a keyboard device on its way in: the steps that only belong
//! to physical keyboards, in their order, before xkb and the shortcuts
//! ([`NovaState::key`]). The headless backend's virtual keyboard comes
//! this way too. Before all of them the key passes the filter of how
//! presses count ([`crate::keyboard::access`]), which calls this.

use super::key_path::{self, KeyPort};
use crate::keyboard::access::{Cue, Out};
use crate::{frame::clock::Redraw, settings::LayoutSwitch, state::NovaState};
use smithay::{
    backend::input::KeyState,
    input::keyboard::Keycode,
    reexports::calloop::timer::{TimeoutAction, Timer},
};
use std::time::Duration;

impl NovaState {
    /// A key of a device at `time` ms (CLOCK_MONOTONIC, as libinput and
    /// the virtual keyboard stamp it): what the filter of how presses
    /// count makes of it goes on.
    pub(crate) fn device_key(&mut self, code: Keycode, state: KeyState, time: u32) {
        let evdev = code.raw().saturating_sub(8);
        let out = self.input.access_mut().key(evdev, state == KeyState::Pressed, time, self.settings.keys());
        self.access_out(out, time);
    }

    /// What the filter gave: the switch five Shifts turned, sounds, keys,
    /// the slow keys' timer, the indicator.
    pub(crate) fn access_out(&mut self, out: Out, time: u32) {
        for cue in out.cues {
            self.access_sound(cue);
        }
        for (key, pressed) in out.keys {
            self.device_key_on(Keycode::new(key + 8), if pressed { KeyState::Pressed } else { KeyState::Released }, time);
        }
        // After the keys: the Shifts that switched were sticky keys' own,
        // not a double Shift of the layout switcher.
        if let Some(on) = out.sticky_now {
            tracing::info!(on, "keyboard: five Shifts switched sticky keys");
            self.settings.keys_mut().access.sticky = on;
            self.settings.save();
            self.frame.redraw(Redraw::Settings);
        }
        self.arm_slow_keys();
        if self.input.access_mut().follow(self.settings.keys().access.sticky_show) {
            self.frame.redraw(Redraw::Keys);
        }
    }

    /// One timer for the slow key due soonest, only while one waits: in
    /// idle nothing ticks.
    fn arm_slow_keys(&mut self) {
        let due = self.input.access().deadline(self.input_now());
        if let Some(token) = self.input.access_mut().swap_timer(None) {
            self.loop_handle.remove(token);
        }
        let Some(ms) = due else { return };
        let timer = self.loop_handle.insert_source(Timer::from_duration(Duration::from_millis(ms.into())), |_, _, state| {
            state.input.access_mut().swap_timer(None);
            let now = state.input_now();
            let out = state.input.access_mut().tick(now, state.settings.keys());
            // `access_out` arms the next one, if a key still waits.
            state.access_out(out, now);
            TimeoutAction::Drop
        });
        match timer {
            Ok(token) => {
                self.input.access_mut().swap_timer(Some(token));
            }
            Err(e) => tracing::warn!(error = %e.error, "keyboard: cannot time slow keys; a waiting key is dropped at its release"),
        }
    }

    /// The input clock now, in ms: the clock key events are stamped in.
    pub(crate) fn input_now(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    /// The filter's sounds help the hands, they are not decoration: heard
    /// with the interface sounds off too, in the set chosen in Звук, as
    /// loud as it says (but never silent).
    fn access_sound(&mut self, cue: Cue) {
        use nova_sound::Sound;
        let sound = match cue {
            Cue::Sticky | Cue::SlowTaken => Sound::Press,
            Cue::SlowPress => Sound::Key,
            Cue::On => Sound::SwitchOn,
            Cue::Off => Sound::SwitchOff,
        };
        self.preview_sound(crate::chrome::sounds::Heard::of(sound), sound);
    }

    /// What the indicator of stuck modifiers shows.
    pub(crate) fn stuck_keys_view(&self) -> Vec<(&'static str, bool)> {
        self.input.access().shown(self.mac_layout())
    }

    /// A key of a keyboard device (or of the headless backend's virtual
    /// keyboard), after the ISO swap: the steps of [`key_path::route`]
    /// take it in turn before xkb.
    pub(crate) fn device_key_on(&mut self, code: Keycode, state: KeyState, time: u32) {
        key_path::route(self, code.raw().saturating_sub(8), state == KeyState::Pressed, time);
    }
}

fn key_state(pressed: bool) -> KeyState {
    if pressed { KeyState::Pressed } else { KeyState::Released }
}

/// The shell is the port of the key path.
impl KeyPort for NovaState {
    fn mod_switch(&mut self, evdev: u32, pressed: bool) {
        if self.input.mod_switch_mut().key(evdev, pressed) && self.settings.switch() == LayoutSwitch::CtrlShift {
            self.next_layout();
        }
    }
    fn system_key_up(&mut self, evdev: u32) { NovaState::system_key_up(self, evdev) }
    fn shot_key_up(&mut self, evdev: u32) -> bool { NovaState::shot_key_up(self, evdev) }
    fn locked(&self) -> bool { self.lock.hides_desktop() }
    fn password_shown(&self) -> bool { NovaState::password_shown(self) }
    fn command_bar_open(&self) -> bool { NovaState::command_bar_open(self) }
    fn mac_layout(&self) -> bool { NovaState::mac_layout(self) }
    fn mac_key(&mut self, evdev: u32, pressed: bool, time: u32) -> bool { NovaState::mac_key(self, evdev, key_state(pressed), time) }
    fn xkb(&mut self, evdev: u32, pressed: bool, time: u32) { self.key(Keycode::new(evdev + 8), key_state(pressed), time) }
    fn follow_as_is(&mut self, evdev: u32, pressed: bool) { self.follow_key_as_is(evdev, pressed) }
    fn capture_key(&mut self, evdev: u32, pressed: bool) -> bool { NovaState::capture_key(self, evdev, pressed) }
    fn shot_key(&mut self, evdev: u32) -> bool {
        let taken = NovaState::shot_key(self, evdev);
        if taken {
            self.input.swallowed_keys.press(evdev);
        }
        taken
    }
    fn editing_key(&self) -> bool { self.voice.editing_key() }
    fn passthrough_key(&mut self, evdev: u32, pressed: bool) -> bool { NovaState::passthrough_key(self, evdev, pressed) }
    fn dictation_key(&mut self, evdev: u32, pressed: bool, time: u32) -> bool {
        let taken = NovaState::dictation_key(self, evdev, pressed, time);
        if taken {
            // Dictated text will land before the cursor.
            self.autolayout.reset();
        }
        taken
    }
    fn voice_guards_submit(&mut self, evdev: u32, pressed: bool) -> bool { NovaState::voice_guards_submit(self, evdev, pressed) }
    fn autolayout_key(&mut self, evdev: u32, pressed: bool, time: u32) -> bool { NovaState::autolayout_key(self, Keycode::new(evdev + 8), pressed, time) }
    fn refresh_layout_label(&mut self) { NovaState::refresh_layout_label(self) }
}
