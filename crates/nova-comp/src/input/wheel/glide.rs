// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One notch of the wheel spread over the frames of [`DURATION`]: what part
//! of it goes to the client at each vblank. Pure: time in, pieces out.
//!
//! The distance (`value`) and the notch count (`value120`) go out together
//! and in the same proportion, as a high-resolution wheel sends them: a
//! piece never carries one without the other, and the pieces of a notch add
//! up to exactly its 120. Toolkits read one or the other (foot takes
//! `value` only in frames without `value120`, GTK 4 the reverse); sent
//! apart, the one would scroll and then the other again
//! (`docs/FOREIGN-APPS.md`, «Колесо по кадрам»).

use std::time::{Duration, Instant};

/// How long one notch glides: an ease-out, done well before the next
/// notch of a quick turn (~50–80 ms apart) would pile up much. Chrome's
/// own animation of a notch takes ~220 ms; macOS's line scroll about as
/// long. Shorter here, because the compositor's frames reach the screen a
/// frame or two later than the app's own animation would.
pub const DURATION: Duration = Duration::from_millis(150);

/// The glide starts one 120 Hz frame in: the event's own frame already
/// moves, so the first notch answers at once, not a vblank later.
const LEAD: Duration = Duration::from_micros(8_333);

/// One axis of a glide.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Lane {
    value: f64,
    v120: i32,
    sent_value: f64,
    sent_v120: i32,
}

impl Lane {
    fn left(&self) -> (f64, i32) {
        (self.value - self.sent_value, self.v120 - self.sent_v120)
    }

    fn done(&self) -> bool {
        self.left() == (0.0, 0)
    }

    /// What is left, then `value` and `v120` more, to be sent from nothing.
    fn retarget(&mut self, value: f64, v120: i32) {
        let (v, n) = self.left();
        *self = Lane { value: v + value, v120: n + v120, ..Lane::default() };
    }

    /// The part of the lane due at `frac` (0–1) of the glide that has not
    /// gone yet. Only whole steps of `value120`, with their share of the
    /// distance; a distance without notches goes at once.
    fn take(&mut self, frac: f64) -> Option<(f64, i32)> {
        if self.done() {
            return None;
        }
        let want = if frac >= 1.0 { self.v120 } else { (self.v120 as f64 * frac).round() as i32 };
        let n = want - self.sent_v120;
        if n == 0 && self.v120 != 0 {
            return None;
        }
        let to = if want == self.v120 { self.value } else { self.value * want as f64 / self.v120 as f64 };
        let value = to - self.sent_value;
        self.sent_value = to;
        self.sent_v120 = want;
        Some((value, n))
    }
}

/// A piece of a glide for one frame: per axis (horizontal, vertical) the
/// distance and the `value120` steps, `None` for an axis with nothing now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub lanes: [Option<(f64, i32)>; 2],
    /// The event's time on its own clock, moved on by the glide.
    pub time: u32,
}

/// Notches gliding to one surface.
#[derive(Debug, Clone)]
pub struct Glide {
    start: Instant,
    lanes: [Lane; 2],
    /// The time of the last notch's event and when it came.
    stamp: (u32, Instant),
}

impl Glide {
    pub fn new(now: Instant, time: u32) -> Self {
        Glide { start: now, lanes: [Lane::default(); 2], stamp: (time, now) }
    }

    /// A notch more, `values`/`v120s` per axis, at `now`: what is left and
    /// the new notch glide on together from here.
    pub fn add(&mut self, values: [f64; 2], v120s: [i32; 2], now: Instant, time: u32) {
        for (lane, (v, n)) in self.lanes.iter_mut().zip(values.into_iter().zip(v120s)) {
            lane.retarget(v, n);
        }
        self.start = now.checked_sub(LEAD).unwrap_or(now);
        self.stamp = (time, now);
    }

    /// Whether anything is left to send.
    pub fn moving(&self) -> bool {
        self.lanes.iter().any(|l| !l.done())
    }

    /// What is due by `at`, the time the frame it goes into is shown.
    pub fn step(&mut self, at: Instant) -> Option<Piece> {
        let t = nova_anim::clock::ago(self.start, at).as_secs_f64() / DURATION.as_secs_f64();
        self.piece(ease(t.min(1.0)), at)
    }

    /// Everything left, now: the pointer leaves the surface mid-glide.
    pub fn finish(&mut self, at: Instant) -> Option<Piece> {
        self.piece(1.0, at)
    }

    fn piece(&mut self, frac: f64, at: Instant) -> Option<Piece> {
        let lanes = [self.lanes[0].take(frac), self.lanes[1].take(frac)];
        let (time, then) = self.stamp;
        let time = time.wrapping_add(at.saturating_duration_since(then).as_millis() as u32);
        lanes.iter().any(Option::is_some).then_some(Piece { lanes, time })
    }
}

/// Ease-out cubic: fast at first, settling softly.
fn ease(t: f64) -> f64 {
    1.0 - (1.0 - t).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_micros(8_333);

    /// Every piece of a glide from `now` on, a frame apart.
    fn run(g: &mut Glide, now: Instant) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut at = now;
        while g.moving() {
            out.extend(g.step(at));
            at += FRAME;
            assert!(at < now + DURATION * 2, "a glide ends");
        }
        out
    }

    fn sums(pieces: &[Piece], axis: usize) -> (f64, i32) {
        pieces.iter().filter_map(|p| p.lanes[axis]).fold((0.0, 0), |(v, n), (pv, pn)| (v + pv, n + pn))
    }

    #[test]
    fn a_notch_goes_over_many_frames_and_adds_up_exactly() {
        let t0 = Instant::now();
        let mut g = Glide::new(t0, 1000);
        g.add([0.0, 15.0], [0, 120], t0, 1000);
        let pieces = run(&mut g, t0);
        assert!(pieces.len() >= 8, "{} frames", pieces.len());
        let (v, n) = sums(&pieces, 1);
        assert!((v - 15.0).abs() < 1e-9, "{v}");
        assert_eq!(n, 120, "the client counts one whole notch");
        assert!(pieces.iter().all(|p| p.lanes[0].is_none()));
        assert!(pieces[0].lanes[1].unwrap().1 > 0, "the event's own frame moves");
    }

    #[test]
    fn distance_never_goes_without_its_notches() {
        let t0 = Instant::now();
        let mut g = Glide::new(t0, 0);
        g.add([0.0, -15.0], [0, -120], t0, 0);
        for p in run(&mut g, t0) {
            let (v, n) = p.lanes[1].unwrap();
            assert!(n < 0 && v < 0.0, "{v} {n}");
            assert!((v / n as f64 - 15.0 / 120.0).abs() < 1e-9, "same proportion");
        }
    }

    #[test]
    fn eases_out() {
        let t0 = Instant::now();
        let mut g = Glide::new(t0, 0);
        g.add([0.0, 15.0], [0, 120], t0, 0);
        let pieces = run(&mut g, t0);
        let first = pieces[0].lanes[1].unwrap().1;
        let last = pieces.last().unwrap().lanes[1].unwrap().1;
        assert!(first > last, "{first} then {last}");
    }

    #[test]
    fn a_second_notch_glides_on_with_what_is_left() {
        let t0 = Instant::now();
        let mut g = Glide::new(t0, 0);
        g.add([0.0, 15.0], [0, 120], t0, 0);
        let mut pieces: Vec<Piece> = (0..4).filter_map(|i| g.step(t0 + FRAME * i)).collect();
        g.add([0.0, 15.0], [0, 120], t0 + FRAME * 4, 40);
        pieces.extend(run(&mut g, t0 + FRAME * 4));
        let (v, n) = sums(&pieces, 1);
        assert!((v - 30.0).abs() < 1e-9);
        assert_eq!(n, 240);
    }

    #[test]
    fn finish_sends_the_rest_at_once() {
        let t0 = Instant::now();
        let mut g = Glide::new(t0, 0);
        g.add([15.0, 0.0], [120, 0], t0, 0);
        let first = g.step(t0).unwrap().lanes[0].unwrap();
        let rest = g.finish(t0 + FRAME).unwrap().lanes[0].unwrap();
        assert_eq!(first.1 + rest.1, 120);
        assert!(!g.moving());
        assert_eq!(g.step(t0 + FRAME * 2), None);
    }

    #[test]
    fn the_time_moves_on_from_the_event() {
        let t0 = Instant::now();
        let mut g = Glide::new(t0, 5000);
        g.add([0.0, 15.0], [0, 120], t0, 5000);
        assert_eq!(g.step(t0).unwrap().time, 5000);
        assert_eq!(g.step(t0 + Duration::from_millis(50)).unwrap().time, 5050);
    }
}
