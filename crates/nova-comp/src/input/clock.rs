// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The input clock: CLOCK_MONOTONIC, the clock libinput and the kernel
//! stamp events with. Clients hear every time in it — real events in
//! libinput's stamp, synthetic ones and frame callbacks as
//! [`epoch`]`.elapsed()` — so a toolkit that compares an event's time with
//! a frame's (velocity, kinetic scrolling, double clicks, Chromium's
//! input latency) compares like with like. Mutter, KWin and wlroots do the
//! same; before, synthetic events counted from the compositor's start and
//! jumped back by the machine's uptime against libinput's.
//!
//! Inside, an event's stamp is an [`Instant`] in microseconds
//! ([`stamp_of`]), so `NOVA_PROFILE` measures from the moment the kernel
//! saw it, not from when the loop read it.

use crate::frame::clock::pace::{instant_of, monotonic_now};
use smithay::backend::input::{Event, InputBackend, InputEvent};
use std::time::{Duration, Instant};

/// The [`Instant`] at which CLOCK_MONOTONIC was zero (std's `Instant` is
/// that clock on Linux): `epoch().elapsed()` is CLOCK_MONOTONIC now.
pub fn epoch() -> Instant {
    instant_of(Duration::ZERO, Instant::now(), monotonic_now())
}

/// When the kernel stamped `event` (libinput's microseconds of
/// CLOCK_MONOTONIC), given both clocks read together; `None` for events
/// without a time (devices coming and going).
pub fn stamp_of<B: InputBackend>(event: &InputEvent<B>, now: Instant, mono_now: Duration) -> Option<Instant> {
    let usec = match event {
        InputEvent::Keyboard { event } => event.time(),
        InputEvent::PointerMotion { event } => event.time(),
        InputEvent::PointerMotionAbsolute { event } => event.time(),
        InputEvent::PointerButton { event } => event.time(),
        InputEvent::PointerAxis { event } => event.time(),
        InputEvent::GestureSwipeBegin { event } => event.time(),
        InputEvent::GestureSwipeUpdate { event } => event.time(),
        InputEvent::GestureSwipeEnd { event } => event.time(),
        InputEvent::GesturePinchBegin { event } => event.time(),
        InputEvent::GesturePinchUpdate { event } => event.time(),
        InputEvent::GesturePinchEnd { event } => event.time(),
        InputEvent::GestureHoldBegin { event } => event.time(),
        InputEvent::GestureHoldEnd { event } => event.time(),
        InputEvent::TouchDown { event } => event.time(),
        InputEvent::TouchMotion { event } => event.time(),
        InputEvent::TouchUp { event } => event.time(),
        InputEvent::TouchCancel { event } => event.time(),
        InputEvent::TouchFrame { event } => event.time(),
        InputEvent::TabletToolAxis { event } => event.time(),
        InputEvent::TabletToolProximity { event } => event.time(),
        InputEvent::TabletToolTip { event } => event.time(),
        InputEvent::TabletToolButton { event } => event.time(),
        InputEvent::SwitchToggle { event } => event.time(),
        InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. } | InputEvent::Special(_) => return None,
    };
    Some(stamp_at(usec, now, mono_now))
}

/// The [`Instant`] of a CLOCK_MONOTONIC stamp in microseconds; a stamp
/// from the future (another clock) is taken as now.
fn stamp_at(usec: u64, now: Instant, mono_now: Duration) -> Instant {
    instant_of(Duration::from_micros(usec), now, mono_now)
}

#[cfg(test)]
mod tests {
    use super::{epoch, stamp_at};
    use crate::frame::clock::pace::monotonic_now;
    use std::time::{Duration, Instant};

    #[test]
    fn the_epoch_is_where_the_monotonic_clock_is_zero() {
        let (zero, mono) = (epoch(), monotonic_now());
        let since = zero.elapsed();
        // The two reads come within a millisecond of each other.
        assert!(since >= mono && since - mono < Duration::from_millis(1), "{since:?} vs {mono:?}");
    }

    #[test]
    fn a_stamp_is_the_moment_the_kernel_saw_the_event() {
        let now = Instant::now();
        let mono = Duration::from_secs(1000);
        let at = stamp_at(999_996_000, now, mono);
        assert_eq!(now - at, Duration::from_millis(4));
        // A stamp ahead of now (another clock) is now.
        assert_eq!(stamp_at(2_000_000_000, now, mono), now);
    }
}
