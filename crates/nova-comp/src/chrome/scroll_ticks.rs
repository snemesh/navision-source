// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How far a scroll has gone, in clicks of the sound «Прокрутка»: a wheel
//! clicks at each notch, fingers and other smooth sources each [`STEP`] px of
//! the way. No timer: it only counts the events of the scrolling device.

use crate::input::wheel::WheelEvent;
use smithay::backend::input::AxisSource;

/// A notch of a wheel in its 120ths: a high resolution wheel adds up to it.
const NOTCH: i32 = 120;
/// The way of the fingers between two clicks, in logical pixels: a line or
/// two of text, so reading along is not a rattle.
const STEP: f64 = 50.0;

/// The way counted on one axis, since the last click and the last reversal.
#[derive(Debug, Default, Clone, Copy)]
struct Lane {
    notches: i32,
    way: f64,
}

impl Lane {
    /// `n` more 120ths of a notch: the clicks they complete.
    fn add_notches(&mut self, n: i32) -> u32 {
        if n.signum() == -self.notches.signum() {
            self.notches = 0;
        }
        self.notches += n;
        let clicks = self.notches / NOTCH;
        self.notches -= clicks * NOTCH;
        clicks.unsigned_abs()
    }

    /// `d` more px of the way: the clicks they complete.
    fn add_way(&mut self, d: f64) -> u32 {
        if d * self.way < 0.0 {
            self.way = 0.0;
        }
        self.way += d;
        let clicks = (self.way / STEP).trunc();
        self.way -= clicks * STEP;
        clicks.abs() as u32
    }
}

/// The counters of both axes.
#[derive(Debug, Default)]
pub(crate) struct ScrollTicks {
    lanes: [Lane; 2],
    /// Clicks so far: every click its own noise.
    played: u32,
}

impl ScrollTicks {
    /// The next `e`: whether it completes a click, and that click's variant.
    pub(crate) fn feed(&mut self, e: &WheelEvent) -> Option<u32> {
        let mut clicks = 0;
        for (i, lane) in self.lanes.iter_mut().enumerate() {
            clicks += match e.v120[i] {
                Some(n) if e.source == AxisSource::Wheel => lane.add_notches(n),
                _ => lane.add_way(e.value[i]),
            };
            // Fingers lifted: the next touch starts anew.
            if e.stop[i] {
                *lane = Lane::default();
            }
        }
        (clicks > 0).then(|| {
            self.played = self.played.wrapping_add(1);
            self.played
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel(n: i32) -> WheelEvent {
        WheelEvent { source: AxisSource::Wheel, time: 0, value: [0.0, n as f64 / 8.0], v120: [None, Some(n)], stop: [false; 2], inverted: false }
    }

    fn fingers(d: f64) -> WheelEvent {
        WheelEvent { source: AxisSource::Finger, time: 0, value: [0.0, d], v120: [None; 2], stop: [false; 2], inverted: false }
    }

    fn clicks(t: &mut ScrollTicks, events: &[WheelEvent]) -> usize {
        events.iter().filter(|e| t.feed(e).is_some()).count()
    }

    #[test]
    fn a_wheel_clicks_at_each_notch_a_fine_wheel_when_it_adds_up_to_one() {
        let mut t = ScrollTicks::default();
        assert_eq!(clicks(&mut t, &[wheel(120), wheel(-120), wheel(120)]), 3);
        assert_eq!(clicks(&mut t, &[wheel(40), wheel(40)]), 0);
        assert_eq!(clicks(&mut t, &[wheel(40)]), 1, "the third third is a notch");
    }

    #[test]
    fn a_fine_wheel_turned_back_starts_anew() {
        let mut t = ScrollTicks::default();
        assert_eq!(clicks(&mut t, &[wheel(100), wheel(-40), wheel(-40)]), 0);
        assert_eq!(clicks(&mut t, &[wheel(-40)]), 1, "three thirds the other way, not what was before");
    }

    #[test]
    fn fingers_click_every_fifty_pixels_of_the_way() {
        let mut t = ScrollTicks::default();
        assert_eq!(clicks(&mut t, &[fingers(20.0), fingers(20.0)]), 0);
        assert_eq!(clicks(&mut t, &[fingers(20.0)]), 1);
        assert_eq!(clicks(&mut t, &[fingers(20.0)]), 0, "10 px left over from the last click, 30 now");
        assert_eq!(clicks(&mut t, &[fingers(20.0)]), 1);
    }

    #[test]
    fn turning_back_and_lifting_the_fingers_forget_the_way() {
        let mut t = ScrollTicks::default();
        assert_eq!(clicks(&mut t, &[fingers(40.0), fingers(-40.0)]), 0, "back: not 80 of way, nor 0 left");
        assert_eq!(clicks(&mut t, &[fingers(-9.0)]), 0);
        assert_eq!(clicks(&mut t, &[fingers(-1.0)]), 1);
        assert_eq!(clicks(&mut t, &[fingers(40.0)]), 0);
        assert_eq!(clicks(&mut t, &[WheelEvent { stop: [false, true], ..fingers(0.0) }]), 0);
        assert_eq!(clicks(&mut t, &[fingers(40.0)]), 0, "40 again, not 80");
    }

    #[test]
    fn a_big_jump_is_one_click_and_each_has_its_own_variant() {
        let mut t = ScrollTicks::default();
        let (a, b) = (t.feed(&fingers(500.0)), t.feed(&fingers(500.0)));
        assert!(a.is_some() && b.is_some() && a != b);
    }

    #[test]
    fn the_other_axis_counts_for_itself() {
        let mut t = ScrollTicks::default();
        let side = WheelEvent { value: [30.0, 0.0], ..fingers(0.0) };
        assert_eq!(clicks(&mut t, &[side, fingers(30.0)]), 0);
        assert_eq!(clicks(&mut t, &[side]), 1);
    }
}
