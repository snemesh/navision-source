// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dictation trigger gestures: hold, tap, double-tap hands-free.
//!
//! A pure state machine (a port of Vox's `HoldMachine.swift`): the caller
//! feeds key events and timer ticks with the current time and executes the
//! returned actions. No clock, timers or I/O live here.

use std::time::{Duration, Instant};

/// Hold threshold limits, in milliseconds.
const HOLD_MIN_MS: u32 = 120;
const HOLD_MAX_MS: u32 = 400;
/// Tap window floor: a press released within this is a tap.
const TAP_MS: u64 = 250;
/// Window after a tap in which a second press pins the recording.
const DOUBLE_MS: u64 = 350;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Hold this long before recording starts.
    pub hold: Duration,
    /// Longest press counted as a tap; never shorter than `hold`.
    pub tap: Duration,
    /// Tap-to-press window that pins the recording; zero turns hands-free off.
    pub double: Duration,
}

impl Timing {
    pub fn new(hold_ms: u32, hands_free: bool) -> Self {
        let hold = Duration::from_millis(u64::from(hold_ms.clamp(HOLD_MIN_MS, HOLD_MAX_MS)));
        Self {
            hold,
            tap: hold.max(Duration::from_millis(TAP_MS)),
            double: if hands_free { Duration::from_millis(DOUBLE_MS) } else { Duration::ZERO },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    TriggerDown,
    TriggerUp,
    /// Another key pressed while the trigger is held.
    OtherKey,
    /// Another key pressed while a modifier trigger is held during an
    /// unpinned recording: the trigger was a modifier of a shortcut after all.
    Chord,
    /// The timer scheduled by `Action::ScheduleTick` fired.
    Tick,
    /// Esc, Vox switched off, the session failed, key capture opened.
    Interrupt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    StartCapture,
    Stop,
    Cancel,
    /// The trigger was a modifier of a shortcut: hand it to the application.
    ForwardAsCommand,
    /// Call `handle(Input::Tick, ..)` at this moment.
    ScheduleTick(Instant),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    Armed { since: Instant },
    Recording { pinned: bool },
}

#[derive(Debug)]
pub struct Gesture {
    timing: Timing,
    state: State,
    last_tap: Option<Instant>,
    pressed_at: Option<Instant>,
    down: bool,
}

impl Gesture {
    pub fn new(timing: Timing) -> Self {
        Self { timing, state: State::Idle, last_tap: None, pressed_at: None, down: false }
    }

    pub fn set_timing(&mut self, timing: Timing) {
        self.timing = timing;
    }

    /// The trigger key is physically down (so its release is recognised).
    pub fn is_down(&self) -> bool {
        self.down
    }

    /// Armed: other key presses must be reported to the machine.
    pub fn armed(&self) -> bool {
        matches!(self.state, State::Armed { .. })
    }

    /// Unpinned recording with the trigger still held.
    pub fn recording_held(&self) -> bool {
        matches!(self.state, State::Recording { pinned: false }) && self.down
    }

    pub fn handle(&mut self, input: Input, now: Instant) -> Vec<Action> {
        match input {
            Input::TriggerDown => {
                if self.down {
                    return vec![]; // key autorepeat
                }
                self.down = true;
                self.pressed_at = Some(now);
            }
            Input::TriggerUp => {
                if !self.down {
                    return vec![];
                }
                self.down = false;
            }
            _ => {}
        }
        let t = self.timing;
        match (self.state, input) {
            (State::Idle, Input::TriggerDown) => {
                let double_tap = t.double > Duration::ZERO
                    && self.last_tap.is_some_and(|tap| now.saturating_duration_since(tap) <= t.double);
                if double_tap {
                    self.last_tap = None;
                    self.state = State::Recording { pinned: true };
                    return vec![Action::StartCapture];
                }
                self.state = State::Armed { since: now };
                vec![Action::ScheduleTick(now + t.hold)]
            }
            (State::Armed { since }, Input::Tick) => {
                if now.saturating_duration_since(since) >= t.hold {
                    self.state = State::Recording { pinned: false };
                    vec![Action::StartCapture]
                } else {
                    vec![Action::ScheduleTick(since + t.hold)]
                }
            }
            (State::Armed { since }, Input::TriggerUp) => {
                // A tap or a press whose tick never came: nothing was recorded.
                self.state = State::Idle;
                self.last_tap = (now.saturating_duration_since(since) <= t.tap).then_some(now);
                vec![]
            }
            (State::Armed { .. }, Input::OtherKey) => {
                self.last_tap = None;
                self.state = State::Idle;
                vec![Action::ForwardAsCommand]
            }
            (State::Recording { pinned: false }, Input::Chord) if self.down => {
                // A slow shortcut: the recording goes, the trigger reaches the application.
                self.last_tap = None;
                self.state = State::Idle;
                vec![Action::Cancel, Action::ForwardAsCommand]
            }
            (State::Recording { pinned: false }, Input::TriggerUp) => {
                let was_tap = self.pressed_at.is_some_and(|p| now.saturating_duration_since(p) <= t.tap);
                self.state = State::Idle;
                self.last_tap = was_tap.then_some(now);
                vec![if was_tap { Action::Cancel } else { Action::Stop }]
            }
            (State::Recording { pinned: true }, Input::TriggerDown) => {
                // The press that stops the pin never seeds the next one.
                self.last_tap = None;
                self.state = State::Idle;
                vec![Action::Stop]
            }
            (State::Recording { .. }, Input::Interrupt) => {
                self.last_tap = None;
                self.state = State::Idle;
                vec![Action::Cancel]
            }
            (_, Input::Interrupt) => {
                self.last_tap = None;
                self.state = State::Idle;
                vec![]
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    //! Tests for T1 (04-backlog.md): every row of the transition table in
    //! 02-architecture.md "Модель данных". Time is a fixed base `Instant`
    //! plus offsets, so nothing waits on the real clock.

    use super::*;
    use std::time::{Duration, Instant};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Default timing: hold 120 ms, tap 250 ms, double 350 ms.
    fn machine() -> Gesture {
        Gesture::new(Timing::new(120, true))
    }

    /// Press at `t0`, tick at the threshold: the machine is recording, unpinned.
    fn recording(g: &mut Gesture, t0: Instant) {
        assert_eq!(g.handle(Input::TriggerDown, t0), vec![Action::ScheduleTick(t0 + ms(120))]);
        assert_eq!(g.handle(Input::Tick, t0 + ms(120)), vec![Action::StartCapture]);
    }

    #[test]
    fn timing_clamps_hold() {
        let low = Timing::new(50, true);
        assert_eq!(low.hold, ms(120));
        assert_eq!(low.tap, ms(250));
        assert_eq!(low.double, ms(350));

        let high = Timing::new(500, true);
        assert_eq!(high.hold, ms(400));
        assert_eq!(high.tap, ms(400));

        let mid = Timing::new(300, true);
        assert_eq!(mid.hold, ms(300));
        assert_eq!(mid.tap, ms(300));

        let edge = Timing::new(120, true);
        assert_eq!(edge.hold, ms(120));
        assert_eq!(edge.tap, ms(250));

        let off = Timing::new(200, false);
        assert_eq!(off.double, Duration::ZERO);
        assert_eq!(off.hold, ms(200));
        assert_eq!(off.tap, ms(250));
    }

    #[test]
    fn tap_does_not_record() {
        let mut g = machine();
        let t0 = Instant::now();
        assert!(!g.is_down());
        assert!(!g.armed());

        assert_eq!(g.handle(Input::TriggerDown, t0), vec![Action::ScheduleTick(t0 + ms(120))]);
        assert!(g.is_down());
        assert!(g.armed());

        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(80)), vec![]);
        assert!(!g.is_down());
        assert!(!g.armed());

        // The pending tick fires after release: nothing happens (Idle + Tick).
        assert_eq!(g.handle(Input::Tick, t0 + ms(120)), vec![]);
        assert!(!g.armed());

        // last_tap was remembered: a press within `double` of the release pins.
        assert_eq!(g.handle(Input::TriggerDown, t0 + ms(80) + ms(350)), vec![Action::StartCapture]);
        assert!(!g.armed());
    }

    #[test]
    fn hold_starts_capture_on_tick() {
        let mut g = machine();
        let t0 = Instant::now();
        assert_eq!(g.handle(Input::TriggerDown, t0), vec![Action::ScheduleTick(t0 + ms(120))]);
        // A late tick still starts the capture.
        assert_eq!(g.handle(Input::Tick, t0 + ms(130)), vec![Action::StartCapture]);
        assert!(!g.armed());
        assert!(g.is_down());
        // A second tick while recording does nothing.
        assert_eq!(g.handle(Input::Tick, t0 + ms(200)), vec![]);
    }

    #[test]
    fn early_tick_reschedules() {
        let mut g = machine();
        let t0 = Instant::now();
        g.handle(Input::TriggerDown, t0);
        assert_eq!(g.handle(Input::Tick, t0 + ms(50)), vec![Action::ScheduleTick(t0 + ms(120))]);
        assert!(g.armed());
        assert_eq!(g.handle(Input::Tick, t0 + ms(120)), vec![Action::StartCapture]);
    }

    #[test]
    fn release_within_tap_after_threshold_cancels() {
        let mut g = machine();
        let t0 = Instant::now();
        recording(&mut g, t0);
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(250)), vec![Action::Cancel]);
        assert!(!g.is_down());
        assert!(!g.armed());
        // last_tap = release time: the next press within `double` pins.
        assert_eq!(g.handle(Input::TriggerDown, t0 + ms(250) + ms(300)), vec![Action::StartCapture]);
    }

    #[test]
    fn release_after_tap_stops() {
        let mut g = machine();
        let t0 = Instant::now();
        recording(&mut g, t0);
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(251)), vec![Action::Stop]);
        assert!(!g.is_down());
        assert!(!g.armed());
        // A stop does not remember a tap: the next quick press only arms.
        let t1 = t0 + ms(251) + ms(100);
        assert_eq!(g.handle(Input::TriggerDown, t1), vec![Action::ScheduleTick(t1 + ms(120))]);
    }

    #[test]
    fn late_timer_release_after_tap_is_silent() {
        let mut g = machine();
        let t0 = Instant::now();
        g.handle(Input::TriggerDown, t0);
        // The tick never arrived; held longer than `tap`: nothing was recorded.
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(300)), vec![]);
        assert!(!g.armed());
        assert!(!g.is_down());
        // Not a tap: the next press arms instead of pinning.
        let t1 = t0 + ms(400);
        assert_eq!(g.handle(Input::TriggerDown, t1), vec![Action::ScheduleTick(t1 + ms(120))]);
    }

    #[test]
    fn other_key_while_armed_forwards_and_idles() {
        let mut g = machine();
        let t0 = Instant::now();
        // A tap first, so last_tap is set and must then be cleared by the combo.
        g.handle(Input::TriggerDown, t0);
        g.handle(Input::TriggerUp, t0 + ms(50)); // last_tap = t0+50
        let t2 = t0 + ms(450); // 400 ms after tap: arms
        g.handle(Input::TriggerDown, t2);
        assert!(g.armed());
        assert_eq!(g.handle(Input::OtherKey, t2 + ms(30)), vec![Action::ForwardAsCommand]);
        assert!(!g.armed());
        // Release of the trigger after the combo: silent, and not a tap.
        assert_eq!(g.handle(Input::TriggerUp, t2 + ms(60)), vec![]);
        assert!(!g.is_down());
        // The pending tick does nothing in Idle.
        assert_eq!(g.handle(Input::Tick, t2 + ms(120)), vec![]);
        // A press 90 ms after that release arms (no pin): last_tap is cleared.
        let t3 = t2 + ms(150);
        assert_eq!(g.handle(Input::TriggerDown, t3), vec![Action::ScheduleTick(t3 + ms(120))]);
    }

    #[test]
    fn other_key_while_recording_is_ignored() {
        let mut g = machine();
        let t0 = Instant::now();
        recording(&mut g, t0);
        assert_eq!(g.handle(Input::OtherKey, t0 + ms(200)), vec![]);
        assert!(!g.armed());
        assert!(g.is_down());
        // Still recording unpinned: the release stops it.
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(600)), vec![Action::Stop]);
    }

    #[test]
    fn chord_during_unpinned_recording_cancels_and_forwards() {
        let mut g = machine();
        let t0 = Instant::now();
        recording(&mut g, t0);
        assert!(g.recording_held());
        // Cancel first (the recording goes), then the trigger reaches the application.
        assert_eq!(g.handle(Input::Chord, t0 + ms(400)), vec![Action::Cancel, Action::ForwardAsCommand]);
        assert!(!g.armed());
        assert!(!g.recording_held());
        assert!(g.is_down(), "the trigger is still held");
        // Its release is silent and not a tap: the next quick press only arms.
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(450)), vec![]);
        let t1 = t0 + ms(500);
        assert_eq!(g.handle(Input::TriggerDown, t1), vec![Action::ScheduleTick(t1 + ms(120))]);

        // Pinned recording: a chord changes nothing, even while the pinning press is held.
        let mut g = machine();
        g.handle(Input::TriggerDown, t0);
        g.handle(Input::TriggerUp, t0 + ms(50));
        assert_eq!(g.handle(Input::TriggerDown, t0 + ms(100)), vec![Action::StartCapture]);
        assert!(!g.recording_held());
        assert_eq!(g.handle(Input::Chord, t0 + ms(150)), vec![]);
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(200)), vec![]);
        assert_eq!(g.handle(Input::TriggerDown, t0 + ms(3000)), vec![Action::Stop], "still pinned");

        // Idle: nothing.
        let mut g = machine();
        assert_eq!(g.handle(Input::Chord, t0), vec![]);
    }

    #[test]
    fn double_press_pins_recording() {
        let mut g = machine();
        let t0 = Instant::now();
        g.handle(Input::TriggerDown, t0);
        g.handle(Input::TriggerUp, t0 + ms(60)); // tap
        let t1 = t0 + ms(60) + ms(200);
        assert_eq!(g.handle(Input::TriggerDown, t1), vec![Action::StartCapture]);
        assert!(g.is_down());
        assert!(!g.armed());
        // Pinned: release, other keys and ticks change nothing.
        assert_eq!(g.handle(Input::TriggerUp, t1 + ms(100)), vec![]);
        assert!(!g.is_down());
        assert_eq!(g.handle(Input::OtherKey, t1 + ms(500)), vec![]);
        assert_eq!(g.handle(Input::Tick, t1 + ms(600)), vec![]);
        assert!(!g.armed());
    }

    #[test]
    fn press_after_double_window_only_arms() {
        let mut g = machine();
        let t0 = Instant::now();
        g.handle(Input::TriggerDown, t0);
        g.handle(Input::TriggerUp, t0 + ms(60));
        let t1 = t0 + ms(60) + ms(351);
        assert_eq!(g.handle(Input::TriggerDown, t1), vec![Action::ScheduleTick(t1 + ms(120))]);
        assert!(g.armed());
    }

    #[test]
    fn press_stops_pinned_and_its_release_ignored() {
        let mut g = machine();
        let t0 = Instant::now();
        g.handle(Input::TriggerDown, t0);
        g.handle(Input::TriggerUp, t0 + ms(60));
        let t1 = t0 + ms(200);
        assert_eq!(g.handle(Input::TriggerDown, t1), vec![Action::StartCapture]);
        g.handle(Input::TriggerUp, t1 + ms(50));

        let t2 = t1 + ms(3000);
        assert_eq!(g.handle(Input::TriggerDown, t2), vec![Action::Stop]);
        assert!(g.is_down());
        assert!(!g.armed());
        // The release of the stopping press does nothing and is not a tap.
        assert_eq!(g.handle(Input::TriggerUp, t2 + ms(50)), vec![]);
        assert!(!g.is_down());
        let t3 = t2 + ms(150);
        assert_eq!(g.handle(Input::TriggerDown, t3), vec![Action::ScheduleTick(t3 + ms(120))]);
    }

    #[test]
    fn repeated_down_is_collapsed() {
        let mut g = machine();
        let t0 = Instant::now();
        g.handle(Input::TriggerDown, t0);
        // Key autorepeat while armed.
        assert_eq!(g.handle(Input::TriggerDown, t0 + ms(30)), vec![]);
        assert!(g.armed());
        // `since` was not moved by the repeat.
        assert_eq!(g.handle(Input::Tick, t0 + ms(120)), vec![Action::StartCapture]);
        // Autorepeat while recording.
        assert_eq!(g.handle(Input::TriggerDown, t0 + ms(500)), vec![]);
        // `pressed_at` was not moved either: release well after tap stops.
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(600)), vec![Action::Stop]);
        // A release without a press is ignored.
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(700)), vec![]);
        assert!(!g.is_down());
    }

    #[test]
    fn hands_free_off_second_press_arms_again() {
        let mut g = Gesture::new(Timing::new(120, false));
        let t0 = Instant::now();
        g.handle(Input::TriggerDown, t0);
        g.handle(Input::TriggerUp, t0 + ms(60));
        let t1 = t0 + ms(100);
        assert_eq!(g.handle(Input::TriggerDown, t1), vec![Action::ScheduleTick(t1 + ms(120))]);
        assert!(g.armed());
    }

    #[test]
    fn set_timing_applies_to_next_press() {
        let mut g = machine();
        let t0 = Instant::now();
        g.set_timing(Timing::new(400, false));
        assert_eq!(g.handle(Input::TriggerDown, t0), vec![Action::ScheduleTick(t0 + ms(400))]);
        g.handle(Input::TriggerUp, t0 + ms(50));
        // Hands-free now off: a quick second press arms instead of pinning.
        let t1 = t0 + ms(100);
        assert_eq!(g.handle(Input::TriggerDown, t1), vec![Action::ScheduleTick(t1 + ms(400))]);
    }

    #[test]
    fn tap_window_grows_with_hold() {
        let mut g = Gesture::new(Timing::new(400, true));
        let t0 = Instant::now();
        assert_eq!(g.handle(Input::TriggerDown, t0), vec![Action::ScheduleTick(t0 + ms(400))]);
        // Released at 350 ms: under hold, under tap (400) - a tap.
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(350)), vec![]);
        assert!(!g.armed());
        // last_tap remembered: the next press within double pins.
        assert_eq!(g.handle(Input::TriggerDown, t0 + ms(350) + ms(200)), vec![Action::StartCapture]);

        // And with hold 400, release at 400 ms after the threshold is still a tap → Cancel.
        let mut g = Gesture::new(Timing::new(400, true));
        assert_eq!(g.handle(Input::TriggerDown, t0), vec![Action::ScheduleTick(t0 + ms(400))]);
        assert_eq!(g.handle(Input::Tick, t0 + ms(400)), vec![Action::StartCapture]);
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(400)), vec![Action::Cancel]);
    }

    #[test]
    fn interrupt_while_recording_cancels() {
        // Unpinned recording.
        let mut g = machine();
        let t0 = Instant::now();
        recording(&mut g, t0);
        assert_eq!(g.handle(Input::Interrupt, t0 + ms(500)), vec![Action::Cancel]);
        assert!(!g.armed());
        // The trigger is still physically down; its release does nothing.
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(600)), vec![]);
        assert!(!g.is_down());

        // Pinned recording.
        let mut g = machine();
        g.handle(Input::TriggerDown, t0);
        g.handle(Input::TriggerUp, t0 + ms(50));
        assert_eq!(g.handle(Input::TriggerDown, t0 + ms(100)), vec![Action::StartCapture]);
        g.handle(Input::TriggerUp, t0 + ms(150));
        assert_eq!(g.handle(Input::Interrupt, t0 + ms(2000)), vec![Action::Cancel]);
        // Idle now: the next press arms, it does not stop anything.
        let t1 = t0 + ms(2100);
        assert_eq!(g.handle(Input::TriggerDown, t1), vec![Action::ScheduleTick(t1 + ms(120))]);
    }

    #[test]
    fn interrupt_elsewhere_resets_silently() {
        // Idle.
        let mut g = machine();
        let t0 = Instant::now();
        assert_eq!(g.handle(Input::Interrupt, t0), vec![]);
        assert!(!g.armed());

        // Armed: back to Idle with no actions; the pending tick does nothing.
        g.handle(Input::TriggerDown, t0 + ms(10));
        assert!(g.armed());
        assert_eq!(g.handle(Input::Interrupt, t0 + ms(50)), vec![]);
        assert!(!g.armed());
        assert_eq!(g.handle(Input::Tick, t0 + ms(130)), vec![]);
        assert_eq!(g.handle(Input::TriggerUp, t0 + ms(140)), vec![]);
        assert!(!g.is_down());
    }

    #[test]
    fn idle_ignores_stray_inputs() {
        let mut g = machine();
        let t0 = Instant::now();
        assert_eq!(g.handle(Input::TriggerUp, t0), vec![]);
        assert_eq!(g.handle(Input::Tick, t0), vec![]);
        assert_eq!(g.handle(Input::OtherKey, t0), vec![]);
        assert!(!g.is_down());
        assert!(!g.armed());
    }
}
