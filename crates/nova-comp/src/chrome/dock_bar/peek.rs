// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Автоскрытие»: when the hidden dock comes out and goes back, as the
//! kit's `pointermove` at the bottom of the screen has it. It comes out as
//! the pointer reaches the bottom edge of the screen it is on, stays while
//! the pointer is over it or near, and goes [`LINGER`] after the pointer
//! left that band. Pure: the pointer's height over the bottom and the time
//! come in, the one deadline goes out ([`Peek::deadline`]).

use std::time::{Duration, Instant};

/// How near the bottom edge the pointer brings the dock out.
pub const EDGE: f32 = 16.0;
/// How long the dock stays after the pointer left it.
pub const LINGER: Duration = Duration::from_millis(400); // not motion: when the dock goes, the server says

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Peek {
    #[default]
    Hidden,
    /// Out, the pointer on it or near.
    Out,
    /// Out, and it goes at this moment unless the pointer comes back.
    Leaving(Instant),
}

impl Peek {
    /// The pointer moved: it is `above` px over the bottom of the dock's
    /// screen (`None`: on another screen), and the dock with the room
    /// around it reaches `band` px up.
    pub fn pointer(&mut self, above: Option<f32>, band: f32, now: Instant) {
        *self = match (*self, above) {
            (_, Some(a)) if a < EDGE => Peek::Out,
            (Peek::Out | Peek::Leaving(_), Some(a)) if a < band => Peek::Out,
            (Peek::Out, _) => Peek::Leaving(now + LINGER),
            (state, _) => state,
        };
    }

    /// Time went on: the dock goes once its deadline passed.
    pub fn tick(&mut self, now: Instant) {
        if matches!(*self, Peek::Leaving(at) if now >= at) {
            *self = Peek::Hidden;
        }
    }

    /// The dock is out.
    pub fn out(self) -> bool {
        self != Peek::Hidden
    }

    /// When it goes, if it is going: the loop wakes then, and only then.
    pub fn deadline(self) -> Option<Instant> {
        match self {
            Peek::Leaving(at) => Some(at),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAND: f32 = 96.0;

    #[test]
    fn the_bottom_edge_brings_it_out_and_it_goes_400_ms_after_the_pointer_left() {
        let t0 = Instant::now();
        let mut p = Peek::default();
        p.pointer(Some(300.0), BAND, t0);
        p.pointer(Some(40.0), BAND, t0);
        assert_eq!(p, Peek::Hidden, "near the bottom is not yet the edge");
        p.pointer(Some(10.0), BAND, t0);
        assert!(p.out() && p.deadline().is_none(), "at the edge it comes out");
        p.pointer(Some(50.0), BAND, t0);
        assert_eq!(p, Peek::Out, "over the dock it stays");
        p.pointer(Some(200.0), BAND, t0);
        assert_eq!(p.deadline(), Some(t0 + LINGER), "it goes 400 ms after the pointer left");
        p.pointer(Some(300.0), BAND, t0 + LINGER / 2);
        assert_eq!(p.deadline(), Some(t0 + LINGER), "moving on does not put it off");
        p.tick(t0 + LINGER / 2);
        assert!(p.out());
        p.tick(t0 + LINGER);
        assert_eq!(p, Peek::Hidden);
        assert_eq!(p.deadline(), None, "hidden, nothing is due");
    }

    #[test]
    fn coming_back_in_time_keeps_it_and_another_screen_counts_as_away() {
        let t0 = Instant::now();
        let mut p = Peek::Out;
        p.pointer(Some(500.0), BAND, t0);
        p.pointer(Some(60.0), BAND, t0 + Duration::from_millis(100));
        assert_eq!(p, Peek::Out, "back over it before it went");
        p.pointer(None, BAND, t0);
        assert!(p.deadline().is_some(), "on another screen the pointer has left");
        p.pointer(Some(-20.0), BAND, t0);
        assert_eq!(p, Peek::Out, "below the dock's bottom (over another program's panel) is the edge too");
    }
}
