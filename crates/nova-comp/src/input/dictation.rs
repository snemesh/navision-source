// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dictation key (Vox) on the keyboard path: which keys go to the
//! gesture machine and which go on, the keys kept from clients while Settings
//! capture a new dictation key, and how a shortcut started with the dictation
//! key still reaches the application.

use crate::frame::clock::Redraw;
use super::key;
use crate::{
    dictation::gesture::{self, Gesture},
    state::NovaState,
    dictation::trigger::{CaptureOutcome, Mods, TriggerKey},
};
use smithay::{backend::input::KeyState, input::keyboard::Keycode};
use std::time::Instant;

/// Keys whose press the compositor kept from clients (dictation key capture).
/// Their releases must not reach clients either.
#[derive(Debug, Default)]
pub struct SwallowedKeys(std::collections::HashSet<u32>);

impl SwallowedKeys {
    pub fn press(&mut self, code: u32) {
        self.0.insert(code);
    }

    /// Whether this release belongs to a swallowed press (and is swallowed too).
    pub fn release(&mut self, code: u32) -> bool {
        self.0.remove(&code)
    }

    /// Keep auto-repeat and the release paired with an intercepted press.
    fn intercept(&mut self, code: u32, pressed: bool) -> bool {
        if pressed { self.0.contains(&code) } else { self.release(code) }
    }

    /// Modifiers among the swallowed keys still held.
    fn mods(&self) -> crate::dictation::trigger::Mods {
        let held = |codes: [u32; 2]| codes.iter().any(|c| self.0.contains(c));
        crate::dictation::trigger::Mods { ctrl: held([29, 97]), alt: held([56, 100]), shift: held([42, 54]), logo: held([125, 126]) }
    }
}

/// Where a key goes with respect to the dictation gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRoute {
    /// The dictation key: swallowed, this input goes to the gesture machine.
    Trigger(gesture::Input),
    /// Esc while recording: swallowed; `Interrupt` to the machine and `voice_cancel(false)`.
    CancelRecording,
    /// Any other key: goes on the usual path; when `other_key` is set,
    /// `Input::OtherKey` is fed to the machine first.
    Pass { other_key: bool },
    /// Another key while a bare modifier trigger is held in an unpinned
    /// recording: `Input::Chord` to the machine, then the key goes on.
    Chord,
}

/// `mods.logo` is xkb `logo` or `cmd_held` in macOS mode.
pub fn route_key(trigger: &TriggerKey, code: u32, pressed: bool, mods: Mods, gesture: &Gesture, recording: bool) -> KeyRoute {
    if !pressed {
        // Modifiers of a combination may be up already: the release is known by code.
        return if code == trigger.code && gesture.is_down() { KeyRoute::Trigger(gesture::Input::TriggerUp) } else { KeyRoute::Pass { other_key: false } };
    }
    if trigger.matches_press(code, mods) || (code == trigger.code && gesture.is_down()) {
        return KeyRoute::Trigger(gesture::Input::TriggerDown);
    }
    if code == key::ESC && recording {
        return KeyRoute::CancelRecording;
    }
    if trigger.is_bare_modifier() && gesture.recording_held() {
        return KeyRoute::Chord;
    }
    KeyRoute::Pass { other_key: gesture.armed() }
}

/// How a shortcut started with the dictation key reaches the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardMode {
    /// macOS mode, Meta trigger: it acts as ⌘ (`cmd_held`).
    VirtualCmd,
    /// The trigger's own press goes to the client, then the other key.
    Replay,
}

pub fn forward_mode(trigger: &TriggerKey, mac_mode: bool) -> ForwardMode {
    use crate::keyboard::mackeys::ev::{LEFTMETA, RIGHTMETA};
    let bare = *trigger == TriggerKey { code: trigger.code, ..TriggerKey::default() };
    if mac_mode && bare && (trigger.code == LEFTMETA || trigger.code == RIGHTMETA) { ForwardMode::VirtualCmd } else { ForwardMode::Replay }
}

/// Vox off: the dictation key is an ordinary key, except the release of a
/// press the machine already took.
pub fn takes_dictation_key(voice_enabled: bool, gesture: &Gesture) -> bool {
    voice_enabled || gesture.is_down()
}

/// What reaches the client when a shortcut is made with the dictation key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerReplay {
    Press(u32),
    Release(u32),
    /// `cmd_held` on (macOS mode).
    CmdDown,
    CmdUp,
}

/// The dictation key handed to the application until it is released.
#[derive(Debug, Default)]
pub struct ForwardedTrigger {
    replayed: Option<u32>,
    virtual_cmd: bool,
}

impl ForwardedTrigger {
    pub fn forward(&mut self, mode: ForwardMode, code: u32) -> TriggerReplay {
        match mode {
            ForwardMode::VirtualCmd => {
                self.virtual_cmd = true;
                TriggerReplay::CmdDown
            }
            ForwardMode::Replay => {
                self.replayed = Some(code);
                TriggerReplay::Press(code)
            }
        }
    }

    /// The dictation key was released: the pair of what `forward` gave, once.
    pub fn release(&mut self) -> Vec<TriggerReplay> {
        let mut out: Vec<_> = self.replayed.take().map(TriggerReplay::Release).into_iter().collect();
        if std::mem::take(&mut self.virtual_cmd) {
            out.push(TriggerReplay::CmdUp);
        }
        out
    }
}

/// What the compositor does for one gesture action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceCall {
    Start,
    Stop,
    Cancel { silent: bool },
    Forward,
    Schedule(Instant),
}

/// `escape`: the action answers Esc, so a cancel says «Запись отменена».
pub fn voice_call(action: gesture::Action, escape: bool) -> VoiceCall {
    match action {
        gesture::Action::StartCapture => VoiceCall::Start,
        gesture::Action::Stop => VoiceCall::Stop,
        gesture::Action::Cancel => VoiceCall::Cancel { silent: !escape },
        gesture::Action::ForwardAsCommand => VoiceCall::Forward,
        gesture::Action::ScheduleTick(at) => VoiceCall::Schedule(at),
    }
}

impl NovaState {
    /// Dictation key capture and releases of swallowed keys. Returns whether
    /// the key was used here and must not go further.
    pub(super) fn capture_key(&mut self, evdev: u32, pressed: bool) -> bool {
        let Some(capture) = self.input.voice_capture.as_mut() else {
            // A kept Enter must stay kept through auto-repeat even if the
            // transcript finishes before the physical key is released.
            return self.input.swallowed_keys.intercept(evdev, pressed);
        };
        let mut mods = self.input.swallowed_keys.mods();
        if let Some(keyboard) = self.seat.get_keyboard() {
            // Modifiers held since before the capture are known to xkb.
            let held = keyboard.modifier_state();
            mods.ctrl |= held.ctrl;
            mods.alt |= held.alt;
            mods.shift |= held.shift;
            mods.logo |= held.logo;
        }
        let outcome = capture.feed(evdev, pressed, mods);
        let used = if pressed {
            self.input.swallowed_keys.press(evdev);
            true
        } else {
            // A key pressed before the capture was seen by the client; its release goes there too.
            self.input.swallowed_keys.release(evdev)
        };
        match outcome {
            Some(CaptureOutcome::Done(key)) => {
                self.input.voice_capture = None;
                self.settings.set_voice_trigger(key);
                self.settings.save();
                tracing::info!(code = key.code, label = %key.label(), "dictation key assigned");
                self.frame.redraw(Redraw::Keys);
            }
            Some(CaptureOutcome::Cancelled) => {
                self.input.voice_capture = None;
                tracing::info!("dictation key capture cancelled");
                self.frame.redraw(Redraw::Keys);
            }
            None => {}
        }
        used
    }

    /// The dictation key and keys around it. Returns whether the key was used
    /// here and must not go further.
    pub(super) fn dictation_key(&mut self, evdev: u32, pressed: bool, time: u32) -> bool {
        let mut mods = Mods::default();
        if let Some(keyboard) = self.seat.get_keyboard() {
            let held = keyboard.modifier_state();
            mods = Mods { ctrl: held.ctrl, alt: held.alt, shift: held.shift, logo: held.logo };
        }
        if self.mac_layout() {
            mods.logo |= self.input.cmd_held;
        }
        if !takes_dictation_key(self.settings.voice_enabled(), self.voice.gesture()) {
            return false;
        }
        let trigger = self.settings.voice_trigger();
        match route_key(&trigger, evdev, pressed, mods, self.voice.gesture(), self.voice_recording()) {
            KeyRoute::Trigger(input) => {
                self.run_gesture(input, false, time);
                if input == gesture::Input::TriggerUp {
                    // A shortcut made with the dictation key gets its release.
                    for replay in self.voice.forwarded_mut().release() {
                        self.replay_trigger(replay, time);
                    }
                }
                true
            }
            KeyRoute::CancelRecording => {
                self.input.swallowed_keys.press(evdev);
                self.run_gesture(gesture::Input::Interrupt, true, time);
                if self.voice_recording() {
                    self.voice_cancel(false);
                }
                true
            }
            KeyRoute::Pass { other_key } => {
                if other_key {
                    self.run_gesture(gesture::Input::OtherKey, false, time);
                }
                false
            }
            KeyRoute::Chord => {
                self.run_gesture(gesture::Input::Chord, false, time);
                false
            }
        }
    }

    /// Feed the gesture machine and carry out its actions. `escape`: the
    /// input answers Esc.
    pub fn run_gesture(&mut self, input: gesture::Input, escape: bool, time: u32) {
        for action in self.voice.gesture_mut().handle(input, Instant::now()) {
            match voice_call(action, escape) {
                VoiceCall::Start => {
                    if !self.voice_start() {
                        // Nothing started: the machine only goes back to idle.
                        self.reset_gesture();
                    }
                }
                VoiceCall::Stop => self.voice_stop(),
                VoiceCall::Cancel { silent } => self.voice_cancel(silent),
                VoiceCall::Forward => {
                    let mode = forward_mode(&self.settings.voice_trigger(), self.mac_layout());
                    let replay = self.voice.forwarded_mut().forward(mode, self.settings.voice_trigger().code);
                    self.replay_trigger(replay, time);
                }
                VoiceCall::Schedule(at) => self.schedule_gesture_tick(at),
            }
        }
    }

    fn replay_trigger(&mut self, replay: TriggerReplay, time: u32) {
        match replay {
            TriggerReplay::Press(code) => self.key(Keycode::new(code + 8), KeyState::Pressed, time),
            TriggerReplay::Release(code) => self.key(Keycode::new(code + 8), KeyState::Released, time),
            TriggerReplay::CmdDown => self.input.cmd_held = true,
            TriggerReplay::CmdUp => self.input.cmd_held = false,
        }
    }

    /// One pending timer for the gesture; a new deadline replaces the old one.
    fn schedule_gesture_tick(&mut self, at: Instant) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        if let Some(token) = self.voice.swap_tick_token(None) {
            self.loop_handle.remove(token);
        }
        let inserted = self.loop_handle.insert_source(Timer::from_deadline(at), |_, _, state| {
            // The source is dropped on return: its token must not be removed later.
            state.voice.swap_tick_token(None);
            let time = state.start.elapsed().as_millis() as u32;
            state.run_gesture(gesture::Input::Tick, false, time);
            TimeoutAction::Drop
        });
        match inserted {
            Ok(token) => { self.voice.swap_tick_token(Some(token)); }
            Err(err) => {
                tracing::warn!(error = %err.error, "vox: cannot schedule the dictation key timer");
                self.interrupt_gesture();
            }
        }
    }

    /// Vox switched off, key capture opened: the gesture stops, a recording it
    /// started is cancelled without «Запись отменена».
    pub fn interrupt_gesture(&mut self) {
        let time = self.start.elapsed().as_millis() as u32;
        self.run_gesture(gesture::Input::Interrupt, false, time);
    }

    /// Back to idle without carrying out anything: nothing of the gesture runs.
    pub fn reset_gesture(&mut self) {
        let _ = self.voice.gesture_mut().handle(gesture::Input::Interrupt, Instant::now());
    }

    /// Settings closed or left the Vox section: an unfinished capture ends.
    pub(crate) fn end_voice_capture(&mut self) {
        if self.input.voice_capture.take().is_some() {
            tracing::info!("dictation key capture ended with Settings");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intercepted_submit_stays_blocked_until_a_fresh_press() {
        let mut keys = SwallowedKeys::default();
        keys.press(key::ENTER);
        // Recognition can finish while Enter is held. Auto-repeat must not
        // submit; only a fresh physical press after release may reach the app.
        assert!(keys.intercept(key::ENTER, true));
        assert!(keys.intercept(key::ENTER, true));
        assert!(!keys.intercept(30, true));
        assert!(keys.intercept(key::ENTER, false));
        assert!(!keys.intercept(key::ENTER, true));
        assert!(!keys.intercept(key::ENTER, false));
    }

    #[test]
    fn release_of_swallowed_key_is_not_forwarded() {
        const ESC: u32 = 1;
        const D: u32 = 32;
        const CTRL: u32 = 29;
        const F13: u32 = 183;
        let mut keys = SwallowedKeys::default();
        // Ctrl+D captured: both presses are swallowed, so neither release reaches the client.
        keys.press(CTRL);
        keys.press(D);
        assert!(keys.release(D), "release of a swallowed press is swallowed");
        assert!(keys.release(CTRL));
        assert!(!keys.release(D), "the entry is used up: a later release goes to the client");
        assert!(!keys.release(CTRL));
        // A key pressed before capture started was seen by the client; its release must reach it too.
        assert!(!keys.release(F13), "never swallowed → forwarded");
        // Esc that cancels capture is swallowed with its release.
        keys.press(ESC);
        assert!(keys.release(ESC), "Esc release after cancel is swallowed");
        assert!(!keys.release(ESC));
        // Key repeat: several presses of one key, one release.
        keys.press(F13);
        keys.press(F13);
        assert!(keys.release(F13));
        assert!(!keys.release(F13));
    }

    // ---- T9 (04-backlog.md): the dictation key drives the gesture machine. ----

    use crate::dictation::gesture::{Action as G, Gesture, Input, Timing};
    use crate::dictation::trigger::{Mods, TriggerKey};
    use std::time::{Duration, Instant};

    const RIGHT_META: u32 = 126;
    const LEFT_META: u32 = 125;
    const F13: u32 = 183;
    const KEY_C: u32 = 46;
    const KEY_D: u32 = 32;
    const ESC: u32 = 1;

    fn none() -> Mods {
        Mods::default()
    }

    fn bare(code: u32) -> TriggerKey {
        TriggerKey { code, ..TriggerKey::default() }
    }

    fn machine() -> Gesture {
        Gesture::new(Timing::new(200, true))
    }

    /// Route a key and, like the compositor does, feed the machine what the route asks for.
    fn step(trigger: &TriggerKey, g: &mut Gesture, code: u32, pressed: bool, mods: Mods, recording: bool, now: Instant) -> (KeyRoute, Vec<G>) {
        let route = route_key(trigger, code, pressed, mods, g, recording);
        let actions = match route {
            KeyRoute::Trigger(input) => g.handle(input, now),
            KeyRoute::CancelRecording => g.handle(Input::Interrupt, now),
            KeyRoute::Pass { other_key: true } => g.handle(Input::OtherKey, now),
            KeyRoute::Pass { other_key: false } => vec![],
            KeyRoute::Chord => g.handle(Input::Chord, now),
        };
        (route, actions)
    }

    #[test]
    fn trigger_press_is_swallowed_and_fed() {
        let t0 = Instant::now();
        let right_cmd = TriggerKey::default();
        let mut g = machine();
        let (route, actions) = step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0);
        assert_eq!(route, KeyRoute::Trigger(Input::TriggerDown), "the dictation key press is kept from clients");
        assert_eq!(actions, vec![G::ScheduleTick(t0 + Duration::from_millis(200))]);
        assert!(g.is_down());

        // A bare trigger matches whatever else is held.
        let g2 = machine();
        let shift = Mods { shift: true, ..none() };
        assert_eq!(route_key(&bare(F13), F13, true, shift, &g2, false), KeyRoute::Trigger(Input::TriggerDown));

        // Autorepeat press while down is still the trigger (swallowed); the machine collapses it.
        let (route, actions) = step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0 + Duration::from_millis(30));
        assert_eq!(route, KeyRoute::Trigger(Input::TriggerDown));
        assert!(actions.is_empty());

        // A combination needs its exact modifiers; logo may come from the virtual ⌘ (cmd_held).
        let cmd_d = TriggerKey { code: KEY_D, logo: true, ..TriggerKey::default() };
        let g3 = machine();
        let logo = Mods { logo: true, ..none() };
        assert_eq!(route_key(&cmd_d, KEY_D, true, logo, &g3, false), KeyRoute::Trigger(Input::TriggerDown));
        assert_eq!(route_key(&cmd_d, KEY_D, true, none(), &g3, false), KeyRoute::Pass { other_key: false }, "plain D goes to the client");
        assert_eq!(
            route_key(&cmd_d, KEY_D, true, Mods { logo: true, ctrl: true, ..none() }, &g3, false),
            KeyRoute::Pass { other_key: false },
            "extra modifiers are a different shortcut"
        );
        // Another key while idle is plain input.
        assert_eq!(route_key(&right_cmd, KEY_C, true, none(), &g3, false), KeyRoute::Pass { other_key: false });
    }

    #[test]
    fn trigger_release_never_forwarded() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let right_cmd = TriggerKey::default();

        // Tap: press and release before the threshold — release still swallowed.
        let mut g = machine();
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0);
        let (route, actions) = step(&right_cmd, &mut g, RIGHT_META, false, none(), false, ms(80));
        assert_eq!(route, KeyRoute::Trigger(Input::TriggerUp));
        assert!(actions.is_empty(), "a tap records nothing");
        assert!(!g.is_down());

        // Hold → recording → release stops; the release is swallowed.
        let mut g = machine();
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0);
        assert_eq!(g.handle(Input::Tick, ms(200)), vec![G::StartCapture]);
        let (route, actions) = step(&right_cmd, &mut g, RIGHT_META, false, none(), true, ms(900));
        assert_eq!(route, KeyRoute::Trigger(Input::TriggerUp));
        assert_eq!(actions, vec![G::Stop]);

        // Combination: modifiers released first, the key is recognised by code alone while down.
        let ctrl_d = TriggerKey { code: KEY_D, ctrl: true, ..TriggerKey::default() };
        let mut g = machine();
        let (route, _) = step(&ctrl_d, &mut g, KEY_D, true, Mods { ctrl: true, ..none() }, false, t0);
        assert_eq!(route, KeyRoute::Trigger(Input::TriggerDown));
        assert_eq!(route_key(&ctrl_d, KEY_D, false, none(), &g, false), KeyRoute::Trigger(Input::TriggerUp));

        // Pinned recording stopped by a press: that press's release is swallowed too.
        let mut g = machine();
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0);
        step(&right_cmd, &mut g, RIGHT_META, false, none(), false, ms(80));
        let (_, actions) = step(&right_cmd, &mut g, RIGHT_META, true, none(), false, ms(200));
        assert_eq!(actions, vec![G::StartCapture], "double press pins");
        step(&right_cmd, &mut g, RIGHT_META, false, none(), true, ms(260));
        let (route, actions) = step(&right_cmd, &mut g, RIGHT_META, true, none(), true, ms(3000));
        assert_eq!((route, actions), (KeyRoute::Trigger(Input::TriggerDown), vec![G::Stop]));
        assert_eq!(route_key(&right_cmd, RIGHT_META, false, none(), &g, false), KeyRoute::Trigger(Input::TriggerUp));

        // A release of the trigger's code that the machine never saw pressed (D pressed
        // without Ctrl went to the client) goes to the client as well.
        let g = machine();
        assert_eq!(route_key(&ctrl_d, KEY_D, false, none(), &g, false), KeyRoute::Pass { other_key: false });
    }

    #[test]
    fn other_key_while_armed_reported_then_forwarded() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let right_cmd = TriggerKey::default();
        let mut g = machine();
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0);
        assert!(g.armed());

        // C while armed: reported to the machine, and C itself still goes on (not swallowed).
        let (route, actions) = step(&right_cmd, &mut g, KEY_C, true, none(), false, ms(50));
        assert_eq!(route, KeyRoute::Pass { other_key: true });
        assert_eq!(actions, vec![G::ForwardAsCommand]);
        assert!(!g.armed(), "the machine is idle after forwarding");
        assert!(g.is_down(), "the trigger is still held");

        // Further keys are plain input; their releases too.
        assert_eq!(route_key(&right_cmd, KEY_C, false, none(), &g, false), KeyRoute::Pass { other_key: false });
        assert_eq!(route_key(&right_cmd, KEY_D, true, none(), &g, false), KeyRoute::Pass { other_key: false });

        // The late timer finds nothing to start.
        assert!(g.handle(Input::Tick, ms(200)).is_empty());

        // The trigger release is still recognised (the caller replays or clears ⌘ on it).
        let (route, actions) = step(&right_cmd, &mut g, RIGHT_META, false, none(), false, ms(300));
        assert_eq!(route, KeyRoute::Trigger(Input::TriggerUp));
        assert!(actions.is_empty());

        // While recording from a non-modifier key, other keys go to the application and are not reported.
        let f13 = bare(F13);
        let mut g = machine();
        step(&f13, &mut g, F13, true, none(), false, t0);
        g.handle(Input::Tick, ms(200));
        assert_eq!(route_key(&f13, KEY_C, true, none(), &g, true), KeyRoute::Pass { other_key: false });
    }

    /// Replays what a forwarded trigger asks for; returns the client's view.
    fn forward(f: &mut ForwardedTrigger, trigger: &TriggerKey, mac: bool, actions: &[G]) -> Vec<TriggerReplay> {
        actions
            .iter()
            .filter(|a| voice_call(**a, false) == VoiceCall::Forward)
            .map(|_| f.forward(forward_mode(trigger, mac), trigger.code))
            .collect()
    }

    #[test]
    fn modifier_held_past_threshold_then_key_is_a_chord() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        const SHIFT: u32 = 42;
        for (trigger, mac, expected) in [
            (bare(RIGHT_META), true, TriggerReplay::CmdDown),
            (bare(RIGHT_META), false, TriggerReplay::Press(RIGHT_META)),
            (bare(SHIFT), false, TriggerReplay::Press(SHIFT)),
        ] {
            let mut g = machine();
            let mut f = ForwardedTrigger::default();
            step(&trigger, &mut g, trigger.code, true, none(), false, t0);
            assert_eq!(g.handle(Input::Tick, ms(200)), vec![G::StartCapture], "{trigger:?}");
            // A slow ⌘C / Shift+A: C comes 300 ms after the modifier.
            let (route, actions) = step(&trigger, &mut g, KEY_C, true, none(), true, ms(300));
            assert_eq!(route, KeyRoute::Chord, "{trigger:?}");
            assert_eq!(actions, vec![G::Cancel, G::ForwardAsCommand], "{trigger:?}");
            assert_eq!(voice_call(G::Cancel, false), VoiceCall::Cancel { silent: true }, "the recording goes quietly");
            // The trigger reaches the client before C, which itself goes on (route is not a swallow).
            assert_eq!(forward(&mut f, &trigger, mac, &actions), vec![expected], "{trigger:?}");
            // C's release and the trigger release: one paired release, nothing recorded.
            assert_eq!(route_key(&trigger, KEY_C, false, none(), &g, false), KeyRoute::Pass { other_key: false });
            let (route, actions) = step(&trigger, &mut g, trigger.code, false, none(), false, ms(400));
            assert_eq!(route, KeyRoute::Trigger(Input::TriggerUp));
            assert!(actions.is_empty());
            let paired = if expected == TriggerReplay::CmdDown { TriggerReplay::CmdUp } else { TriggerReplay::Release(trigger.code) };
            assert_eq!(f.release(), vec![paired], "{trigger:?}");
        }

        // Pinned (hands-free) with a modifier trigger: typing goes through, the recording stays.
        let right_cmd = bare(RIGHT_META);
        let mut g = machine();
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0);
        step(&right_cmd, &mut g, RIGHT_META, false, none(), false, ms(80));
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, ms(200));
        assert_eq!(route_key(&right_cmd, KEY_C, true, none(), &g, true), KeyRoute::Pass { other_key: false }, "pinning press held");
        step(&right_cmd, &mut g, RIGHT_META, false, none(), true, ms(260));
        assert_eq!(route_key(&right_cmd, KEY_C, true, none(), &g, true), KeyRoute::Pass { other_key: false });

        // A combination trigger is not a modifier of someone else's shortcut.
        let ctrl_d = TriggerKey { code: KEY_D, ctrl: true, ..TriggerKey::default() };
        let mut g = machine();
        step(&ctrl_d, &mut g, KEY_D, true, Mods { ctrl: true, ..none() }, false, t0);
        g.handle(Input::Tick, ms(200));
        assert_eq!(route_key(&ctrl_d, KEY_C, true, none(), &g, true), KeyRoute::Pass { other_key: false });
    }

    #[test]
    fn trigger_release_replay_is_paired_once() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        // Replay: armed → other key → the trigger press is replayed → its release once.
        let f13 = bare(F13);
        let mut g = machine();
        let mut f = ForwardedTrigger::default();
        step(&f13, &mut g, F13, true, none(), false, t0);
        let (_, actions) = step(&f13, &mut g, KEY_C, true, none(), false, ms(50));
        assert_eq!(forward(&mut f, &f13, true, &actions), vec![TriggerReplay::Press(F13)]);
        step(&f13, &mut g, F13, false, none(), false, ms(100));
        assert_eq!(f.release(), vec![TriggerReplay::Release(F13)]);
        assert_eq!(f.release(), vec![], "exactly one release");

        // Virtual ⌘: set on the shortcut, cleared on the release, once.
        let right_cmd = bare(RIGHT_META);
        let mut g = machine();
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0);
        let (_, actions) = step(&right_cmd, &mut g, KEY_C, true, none(), false, ms(50));
        assert_eq!(forward(&mut f, &right_cmd, true, &actions), vec![TriggerReplay::CmdDown]);
        assert_eq!(f.release(), vec![TriggerReplay::CmdUp]);
        assert_eq!(f.release(), vec![]);

        // Nothing forwarded (a tap, a recording): the release replays nothing.
        assert_eq!(ForwardedTrigger::default().release(), vec![]);
    }

    #[test]
    fn vox_off_passes_trigger_to_clients() {
        let t0 = Instant::now();
        let right_cmd = TriggerKey::default();
        let g = machine();
        assert!(takes_dictation_key(true, &g));
        assert!(!takes_dictation_key(false, &g), "Vox off: the key is an ordinary key");

        // Vox switched off mid-hold: the press was taken, so its release is taken too.
        let mut g = machine();
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0);
        g.handle(Input::Interrupt, t0 + Duration::from_millis(50));
        assert!(takes_dictation_key(false, &g));
        let (route, actions) = step(&right_cmd, &mut g, RIGHT_META, false, none(), false, t0 + Duration::from_millis(80));
        assert_eq!(route, KeyRoute::Trigger(Input::TriggerUp));
        assert!(actions.is_empty());
        assert!(!takes_dictation_key(false, &g));
    }

    #[test]
    fn forward_mode_meta_in_mac_mode_is_virtual_cmd() {
        assert_eq!(forward_mode(&bare(RIGHT_META), true), ForwardMode::VirtualCmd);
        assert_eq!(forward_mode(&bare(LEFT_META), true), ForwardMode::VirtualCmd);
    }

    #[test]
    fn forward_mode_other_trigger_replays_it() {
        // F13 then C must give the application F13 and «c», not ⌘C (fix В7).
        assert_eq!(forward_mode(&bare(F13), true), ForwardMode::Replay);
        assert_eq!(forward_mode(&bare(F13), false), ForwardMode::Replay);
        assert_eq!(forward_mode(&bare(29), true), ForwardMode::Replay, "left Ctrl as trigger is replayed, not ⌘");
        let ctrl_d = TriggerKey { code: KEY_D, ctrl: true, ..TriggerKey::default() };
        assert_eq!(forward_mode(&ctrl_d, true), ForwardMode::Replay);
        let cmd_d = TriggerKey { code: KEY_D, logo: true, ..TriggerKey::default() };
        assert_eq!(forward_mode(&cmd_d, true), ForwardMode::Replay, "a ⌘ combination is not a Meta trigger");
    }

    #[test]
    fn forward_mode_meta_outside_mac_mode_replays_it() {
        assert_eq!(forward_mode(&bare(RIGHT_META), false), ForwardMode::Replay);
        assert_eq!(forward_mode(&bare(LEFT_META), false), ForwardMode::Replay);
    }

    #[test]
    fn esc_during_recording_interrupts() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let right_cmd = TriggerKey::default();

        // Pinned (hands-free) recording: Esc is swallowed, interrupts, and cancels loudly.
        let mut g = machine();
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, t0);
        step(&right_cmd, &mut g, RIGHT_META, false, none(), false, ms(80));
        step(&right_cmd, &mut g, RIGHT_META, true, none(), false, ms(200));
        step(&right_cmd, &mut g, RIGHT_META, false, none(), true, ms(260));
        let (route, actions) = step(&right_cmd, &mut g, ESC, true, none(), true, ms(2000));
        assert_eq!(route, KeyRoute::CancelRecording);
        assert_eq!(actions, vec![G::Cancel]);
        assert_eq!(voice_call(G::Cancel, true), VoiceCall::Cancel { silent: false }, "Esc shows «Запись отменена»");
        // The machine is idle: the next press only arms.
        assert_eq!(g.handle(Input::TriggerDown, ms(3000)), vec![G::ScheduleTick(ms(3200))]);

        // Esc with no recording is ordinary input (closes Settings, goes to the client…).
        let g = machine();
        assert_eq!(route_key(&right_cmd, ESC, true, none(), &g, false), KeyRoute::Pass { other_key: false });
        // Esc's release is not a recording cancel.
        assert_eq!(route_key(&right_cmd, ESC, false, none(), &g, true), KeyRoute::Pass { other_key: false });
    }

    #[test]
    fn gesture_actions_map_to_voice_calls() {
        let at = Instant::now();
        assert_eq!(voice_call(G::StartCapture, false), VoiceCall::Start);
        assert_eq!(voice_call(G::Stop, false), VoiceCall::Stop);
        // Short tap after the threshold, Vox switched off, session failure, key capture opened:
        // cancel without «Запись отменена» (fix В12).
        assert_eq!(voice_call(G::Cancel, false), VoiceCall::Cancel { silent: true });
        assert_eq!(voice_call(G::ForwardAsCommand, false), VoiceCall::Forward);
        assert_eq!(voice_call(G::ScheduleTick(at), false), VoiceCall::Schedule(at));
    }
}
