// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Every monitor's strip of desktops and the fingers on one of them: a
//! switch sets a strip off from where it stands, fingers hold it where
//! they take it and hand it their speed as they lift, a knock against the
//! end gives and comes back. Strips at rest are dropped: a monitor whose
//! desktops stand still costs nothing. Pure: times come from the caller.

use super::recognize::{Recognizer, Swipe};
use nova_shell_live::desks::{Shown, Strip, BUMP};
use super::track::{follow, release, Tracker};
use nova_anim::Spring;
use nova_core::OutputId;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Fingers on the strip of `output`.
#[derive(Debug)]
struct Drag {
    output: OutputId,
    /// The desktop shown when they touched, and how many there are.
    start: usize,
    count: usize,
    /// Where the strip stood when they touched (mid-way, if it was moving).
    base: f64,
    tracker: Tracker,
}

#[derive(Debug, Default)]
pub struct Slides {
    strips: HashMap<OutputId, Strip>,
    fingers: Recognizer,
    drag: Option<Drag>,
    /// The last step of the springs; `None` while none moves.
    last: Option<Instant>,
}

impl Slides {
    /// `output` went from desktop `from` to `to`: its strip heads there
    /// from where it is. Fingers on it lose it (a key won over them).
    /// `spring` is the look's ([`super::Look::spring`]).
    pub fn switched(&mut self, output: OutputId, from: usize, to: usize, motion: bool, spring: Spring) {
        if self.drag.as_ref().is_some_and(|d| d.output == output) {
            self.drag = None;
        }
        self.strips.entry(output).or_insert_with(|| Strip::new(from)).aim(to, motion, spring);
    }

    /// `output` stands still on the desktop it shows: its strip and the
    /// fingers on it are dropped. Whether there was one.
    pub fn still(&mut self, output: OutputId) -> bool {
        if self.drag.as_ref().is_some_and(|d| d.output == output) {
            self.drag = None;
        }
        self.strips.remove(&output).is_some()
    }

    /// `output` was asked for a desktop past its end at `at`, `toward`
    /// the right (`true`) or the left: the strip gives that way and comes back.
    pub fn bump(&mut self, output: OutputId, at: usize, toward_right: bool) {
        if self.drag.as_ref().is_some_and(|d| d.output == output) {
            return;
        }
        self.strips.entry(output).or_insert_with(|| Strip::new(at)).kick(if toward_right { BUMP } else { -BUMP });
    }

    pub fn swipe_begin(&mut self, fingers: u32) {
        self.fingers.begin(fingers);
        self.drag = None;
    }

    /// The fingers moved by `(dx, dy)` touchpad units at `at` (the event's
    /// time). `here` is the monitor the user works on, the desktop it
    /// shows and how many it has, for a swipe that starts now. The
    /// monitor whose strip moved, to be drawn again.
    pub fn swipe_update(&mut self, dx: f64, dy: f64, at: Duration, here: (OutputId, usize, usize)) -> Option<OutputId> {
        match self.fingers.update(dx, dy) {
            Swipe::Start { dx } => {
                let (output, start, count) = here;
                let base = self.strips.get(&output).map_or(start as f64, Strip::pos);
                self.drag = Some(Drag { output, start, count, base, tracker: Tracker::default() });
                self.drag_by(dx, at)
            }
            Swipe::Move { dx } => self.drag_by(dx, at),
            Swipe::None | Swipe::End { .. } => None,
        }
    }

    fn drag_by(&mut self, dx: f64, at: Duration) -> Option<OutputId> {
        let d = self.drag.as_mut()?;
        let pos = follow(&mut d.tracker, dx, at, d.base, d.start, d.count);
        self.strips.entry(d.output).or_insert_with(|| Strip::new(d.start)).hold(pos);
        Some(d.output)
    }

    /// The fingers lifted: the monitor and the desktop its strip settles
    /// on (the one it started on, if libinput gave the swipe up), going on
    /// at the fingers' speed.
    pub fn swipe_end(&mut self, cancelled: bool, motion: bool) -> Option<(OutputId, usize)> {
        let Swipe::End { cancelled: given_up } = self.fingers.end(cancelled) else { return None };
        let d = self.drag.take()?;
        let strip = self.strips.entry(d.output).or_insert_with(|| Strip::new(d.start));
        let to = release(strip, &d.tracker, d.start, d.count, given_up, motion);
        Some((d.output, to))
    }

    /// The strip of `output` held at `pos`, or with `None` dropped:
    /// frames of a slide caught mid-way, for benchmarks.
    pub fn pin(&mut self, output: OutputId, pos: Option<f64>) {
        match pos {
            Some(pos) => self.strips.entry(output).or_insert_with(|| Strip::new(pos.round().max(0.0) as usize)).hold(pos),
            None => drop(self.strips.remove(&output)),
        }
    }

    #[cfg(test)]
    fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Springs on to `now`; whether any still moves. Strips that came to
    /// rest are dropped (not the one the fingers hold).
    pub fn tick(&mut self, now: Instant) -> bool {
        let dt = f64::from(nova_anim::clock::since(self.last, now));
        let held = self.drag.as_ref().map(|d| d.output);
        let mut moving = false;
        self.strips.retain(|o, s| {
            if Some(*o) == held {
                return true;
            }
            let on = s.step(dt);
            moving |= on;
            on
        });
        self.last = moving.then_some(now);
        moving
    }

    /// The monitors whose strip is off its desktop.
    pub fn outputs(&self) -> impl Iterator<Item = OutputId> + '_ {
        self.strips.keys().copied()
    }

    /// What `output` shows while its strip is off its desktop; `None` at
    /// rest (it shows the desktop it is on, as always).
    pub fn shown(&self, output: OutputId, count: usize, dissolve: bool) -> Option<Vec<Shown>> {
        self.strips.get(&output).map(|s| s.shown(count, dissolve))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: OutputId = OutputId(1);
    const HERE: (OutputId, usize, usize) = (O, 1, 4);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn settle(s: &mut Slides, t0: Instant) -> Instant {
        let mut now = t0;
        s.tick(now);
        for _ in 0..240 {
            now += Duration::from_millis(8);
            if !s.tick(now) {
                break;
            }
        }
        now
    }

    fn pos(s: &Slides) -> f64 {
        s.strips[&O].pos()
    }

    #[test]
    fn a_switch_slides_and_then_costs_nothing() {
        let mut s = Slides::default();
        assert!(s.shown(O, 4, false).is_none(), "at rest: nothing to do");
        s.switched(O, 0, 1, true, Spring::DESK);
        let t0 = Instant::now();
        assert!(!s.tick(t0) || pos(&s) == 0.0, "the first tick only starts the clock");
        assert!(s.tick(t0 + ms(50)));
        let shown = s.shown(O, 4, false).unwrap();
        assert_eq!(shown.len(), 2, "both desktops side by side: {shown:?}");
        settle(&mut s, t0 + ms(50));
        assert!(s.shown(O, 4, false).is_none() && s.last.is_none(), "dropped at rest");
    }

    #[test]
    fn a_second_key_goes_on_from_where_the_first_got() {
        let mut s = Slides::default();
        let t0 = Instant::now();
        s.switched(O, 0, 1, true, Spring::DESK);
        s.tick(t0);
        s.tick(t0 + ms(60));
        let mid = pos(&s);
        assert!(mid > 0.0 && mid < 1.0);
        s.switched(O, 1, 0, true, Spring::DESK);
        assert_eq!(pos(&s), mid, "no jump");
        settle(&mut s, t0 + ms(60));
        assert!(s.shown(O, 4, false).is_none());
    }

    #[test]
    fn fingers_carry_the_strip_and_a_slow_release_settles_on_the_nearer() {
        let mut s = Slides::default();
        s.swipe_begin(3);
        assert_eq!(s.swipe_update(-10.0, 0.0, ms(0), HERE), None, "held back at first");
        assert_eq!(s.swipe_update(-10.0, 0.0, ms(8), HERE), Some(O));
        assert!(s.dragging());
        assert!((pos(&s) - (1.0 + 20.0 / 400.0)).abs() < 1e-6, "one to one: {}", pos(&s));
        for i in 2..30 {
            s.swipe_update(-8.0, 0.0, ms(i * 8), HERE);
        }
        // 20 + 28·8 = 244 units: past the middle. Then the fingers rest before lifting.
        for i in 30..60 {
            s.swipe_update(0.0, 0.0, ms(i * 8), HERE);
        }
        assert_eq!(s.swipe_end(false, true), Some((O, 2)));
        assert!(!s.dragging());
        settle(&mut s, Instant::now());
        assert!(s.shown(O, 4, false).is_none());
    }

    #[test]
    fn a_short_flick_turns_the_page_with_the_fingers_speed() {
        let mut s = Slides::default();
        s.swipe_begin(4);
        for i in 0..8 {
            s.swipe_update(12.0, 0.0, ms(i * 8), HERE);
        }
        let at = pos(&s);
        assert!(at < 1.0 && at > 0.7, "fingers right bring the desktop on the left: {at}");
        assert_eq!(s.swipe_end(false, true), Some((O, 0)));
        assert!(s.strips[&O].target() == 0.0);
    }

    #[test]
    fn a_cancelled_swipe_goes_home() {
        let mut s = Slides::default();
        s.swipe_begin(3);
        for i in 0..40 {
            s.swipe_update(-12.0, 0.0, ms(i * 8), HERE);
        }
        assert_eq!(s.swipe_end(true, true), Some((O, 1)));
    }

    #[test]
    fn past_the_ends_the_strip_gives_only_a_little() {
        let mut s = Slides::default();
        s.swipe_begin(3);
        for i in 0..100 {
            s.swipe_update(20.0, 0.0, ms(i * 8), (O, 0, 4));
        }
        let at = pos(&s);
        assert!(at < 0.0 && at > -0.07, "{at}");
        assert_eq!(s.swipe_end(false, true), Some((O, 0)));
    }

    #[test]
    fn a_key_mid_swipe_takes_the_strip_from_the_fingers() {
        let mut s = Slides::default();
        s.swipe_begin(3);
        for i in 0..10 {
            s.swipe_update(-12.0, 0.0, ms(i * 8), HERE);
        }
        s.switched(O, 1, 3, true, Spring::DESK);
        assert!(!s.dragging());
        assert_eq!(s.swipe_update(-12.0, 0.0, ms(100), HERE), None, "the rest of the swipe does nothing");
        assert_eq!(s.swipe_end(false, true), None);
        assert_eq!(s.strips[&O].target(), 3.0);
    }

    #[test]
    fn a_still_monitor_drops_its_strip_and_the_fingers_on_it() {
        let mut s = Slides::default();
        s.switched(O, 0, 1, true, Spring::DESK);
        assert!(s.still(O));
        assert!(s.shown(O, 4, false).is_none(), "it shows its desktop as it is");
        assert!(!s.still(O), "nothing more to drop");
        s.swipe_begin(3);
        for i in 0..5 {
            s.swipe_update(-12.0, 0.0, ms(i * 8), HERE);
        }
        assert!(s.still(O) && !s.dragging());
        assert_eq!(s.swipe_end(false, true), None, "the rest of the swipe does nothing");
    }

    #[test]
    fn a_knock_at_the_end_comes_back_to_rest() {
        let mut s = Slides::default();
        s.bump(O, 3, true);
        let t0 = Instant::now();
        s.tick(t0);
        assert!(s.tick(t0 + ms(30)));
        assert!(pos(&s) > 3.0);
        settle(&mut s, t0 + ms(30));
        assert!(s.shown(O, 4, false).is_none());
    }

    #[test]
    fn a_pinned_strip_shows_that_place_until_let_go() {
        let mut s = Slides::default();
        s.pin(O, Some(1.5));
        let shown = s.shown(O, 4, false).unwrap();
        assert_eq!(shown.iter().map(|x| (x.workspace, x.shift)).collect::<Vec<_>>(), vec![(1, -0.5), (2, 0.5)]);
        assert!(!s.tick(Instant::now()) || pos(&s) == 1.5);
        s.pin(O, None);
        assert!(s.shown(O, 4, false).is_none());
    }

    #[test]
    fn a_strip_starting_mid_way_is_caught_where_it_is() {
        let mut s = Slides::default();
        let t0 = Instant::now();
        s.switched(O, 0, 1, true, Spring::DESK);
        s.tick(t0);
        s.tick(t0 + ms(40));
        let mid = pos(&s);
        s.swipe_begin(3);
        s.swipe_update(0.0, 0.0, ms(0), HERE);
        s.swipe_update(-16.0, 0.0, ms(8), HERE);
        assert!((pos(&s) - (mid + 16.0 / 400.0)).abs() < 1e-5, "{} vs {mid}", pos(&s));
        assert!(!s.tick(t0 + ms(48)), "a held strip has no spring");
        assert!(s.strips.contains_key(&O), "and it is not dropped");
    }

    /// The ticks after the fingers lift, ms from the lift, as in `super::tests`.
    const AFTER: [u64; 7] = [0, 8, 16, 24, 50, 100, 200];

    /// Where the strip stands at each of [`AFTER`] from `t1` (`None`: at
    /// rest and dropped), and when it came to rest, ms after `t1` (8 ms
    /// frames past the last of [`AFTER`]).
    fn lifted(s: &mut Slides, t1: Instant) -> (Vec<Option<f64>>, u64) {
        let at: Vec<_> = AFTER.iter().map(|&k| {
            s.tick(t1 + ms(k));
            s.strips.get(&O).map(Strip::pos)
        }).collect();
        let mut now = t1 + ms(*AFTER.last().unwrap());
        let mut frames = 0;
        while s.tick(now) && frames < 1000 {
            now += ms(8);
            frames += 1;
        }
        (at, (now - t1).as_millis() as u64)
    }

    fn near(got: Option<f64>, want: Option<f64>, what: &str) {
        let same = match (got, want) {
            (Some(g), Some(w)) => (g - w).abs() < 1e-6,
            (g, w) => g == w,
        };
        assert!(same, "{what}: {got:?}, was {want:?}");
    }

    /// A slow release past the middle (as `super::tests`) heading for
    /// desktop 2, sliding for 50 ms: where it is caught, from `t0`.
    fn sliding_on_to_the_next() -> (Slides, Instant) {
        let mut s = Slides::default();
        s.swipe_begin(3);
        let past = [(-10.0, 0), (-10.0, 8)].into_iter().chain((2..30).map(|i| (-8.0, i * 8))).chain((30..60).map(|i| (0.0, i * 8)));
        for (dx, t) in past {
            s.swipe_update(dx, 0.0, ms(t), HERE);
        }
        assert_eq!(s.swipe_end(false, true), Some((O, 2)));
        let t0 = Instant::now();
        for k in [0, 8, 16, 24, 50] {
            s.tick(t0 + ms(k));
        }
        assert!((pos(&s) - 1.754_776_1).abs() < 1e-6, "on its way: {}", pos(&s));
        (s, t0)
    }

    /// T23b: a second swipe while the strip still slides to the desktop
    /// the first gave takes it where it is (not from that desktop), and
    /// its lift settles and springs it from there. The compositor switched
    /// to desktop 2 at the first lift, so the second starts on 2. Numbers
    /// taken from this code before the lift went to `nova-shell-live`;
    /// the client's lift (`nova_shell_live::desks::slide::release`) must match them.
    #[test]
    fn a_second_swipe_catches_the_sliding_strip_where_it_is() {
        type Case = (&'static str, Vec<(f64, u64)>, [(usize, f64); 2], usize, [f64; 7], u64);
        let cases: [Case; 3] = [
            (
                "on to the next",
                (0..10).map(|i| (-12.0, 1000 + i * 8)).collect(),
                [(1, 1.814_776_1), (9, 2.054_776_2)],
                3,
                [2.054_776_2, 2.101_296_7, 2.161_835_9, 2.229_457_4, 2.450_823_8, 2.751_332_5, 2.957_362_9],
                552,
            ),
            (
                "flicked back",
                (0..8).map(|i| (12.0, 1000 + i * 8)).collect(),
                [(1, 1.694_776_2), (7, 1.514_776_1)],
                1,
                [1.514_776_1, 1.479_547_5, 1.440_473_7, 1.400_213_8, 1.278_519_6, 1.123_723_7, 1.021_011_9],
                520,
            ),
            (
                "caught and let go still",
                [(-10.0, 1000), (-10.0, 1008)].into_iter().chain((2..32).map(|i| (0.0, 1000 + i * 8))).collect(),
                [(1, 1.804_776_1), (31, 1.804_776_1)],
                2,
                [1.804_776_1, 1.809_897_4, 1.819_632_6, 1.832_042_2, 1.877_247_2, 1.943_333_4, 1.990_192_2],
                472,
            ),
        ];
        for (what, events, held, to, after, rest) in cases {
            let (mut s, t0) = sliding_on_to_the_next();
            s.swipe_begin(3);
            let ups: Vec<_> = events.iter().map(|&(dx, t)| s.swipe_update(dx, 0.0, ms(t), (O, 2, 4)).map(|_| pos(&s))).collect();
            assert_eq!(ups[0], None, "{what}: held back at first");
            for (i, w) in held {
                near(ups[i], Some(w), &format!("{what}: after update {i}"));
            }
            assert!(!s.tick(t0 + ms(130)), "{what}: a held strip has no spring");
            assert_eq!(s.swipe_end(false, true), Some((O, to)), "{what}");
            assert_eq!(s.strips[&O].target(), to as f64, "{what}: it heads there");
            let (got, at_rest) = lifted(&mut s, t0 + ms(200));
            for ((k, g), w) in AFTER.iter().zip(got).zip(after) {
                near(g, Some(w), &format!("{what}: {k} ms after the lift"));
            }
            assert_eq!(at_rest, rest, "{what}: the moment it comes to rest");
        }
    }

    /// T23b: with less motion the lift puts the strip on its desktop at
    /// once, with no push of the fingers' speed (a flick too), and the
    /// screen dissolves from the blend the fingers held into it. Numbers
    /// taken from this code before the lift went to `nova-shell-live`.
    #[test]
    fn with_less_motion_the_lift_dissolves_from_the_fingers_blend() {
        let slow: Vec<_> = [(-10.0, 0), (-10.0, 8)].into_iter().chain((2..30).map(|i| (-8.0, i * 8))).chain((30..60).map(|i| (0.0, i * 8))).collect();
        let flick: Vec<_> = (0..8).map(|i| (12.0, i * 8)).collect();
        type Case = (&'static str, u32, Vec<(f64, u64)>, usize, [usize; 2], [Option<[f32; 2]>; 7]);
        let cases: [Case; 2] = [
            (
                "slow, past the middle",
                3,
                slow,
                2,
                [1, 2],
                [
                    Some([0.39, 0.61]),
                    Some([0.370_422_48, 0.629_577_5]),
                    Some([0.330_555_44, 0.669_444_56]),
                    Some([0.274_854_6, 0.725_145_4]),
                    Some([0.114_811_66, 0.885_188_34]),
                    Some([0.006_445_050_2, 0.993_554_95]),
                    None,
                ],
            ),
            (
                "a flick",
                4,
                flick,
                0,
                [0, 1],
                [
                    Some([0.24, 0.76]),
                    Some([0.278_151_04, 0.721_848_96]),
                    Some([0.355_840_68, 0.644_159_3]),
                    Some([0.464_385_87, 0.535_614_13]),
                    Some([0.776_264_55, 0.223_735_45]),
                    Some([0.987_440_4, 0.012_559_593]),
                    None,
                ],
            ),
        ];
        for (what, fingers, events, to, pair, want) in cases {
            let mut s = Slides::default();
            s.swipe_begin(fingers);
            for (dx, t) in events {
                s.swipe_update(dx, 0.0, ms(t), HERE);
            }
            assert_eq!(s.swipe_end(false, false), Some((O, to)), "{what}");
            assert_eq!((pos(&s), s.strips[&O].target()), (to as f64, to as f64), "{what}: there at once");
            let t1 = Instant::now();
            for (&k, w) in AFTER.iter().zip(want) {
                s.tick(t1 + ms(k));
                let got = s.shown(O, 4, true).map(|v| v.iter().map(|x| (x.workspace, x.shift, x.alpha)).collect::<Vec<_>>());
                match w {
                    Some([a, b]) => {
                        let got = got.unwrap_or_else(|| panic!("{what}, {k} ms: at rest already"));
                        let same = got.len() == 2 && got[0].0 == pair[0] && got[1].0 == pair[1] && got.iter().all(|x| x.1 == 0.0) && (got[0].2 - a).abs() < 1e-5 && (got[1].2 - b).abs() < 1e-5;
                        assert!(same, "{what}, {k} ms: {got:?}, was {pair:?} at {a} {b} in place");
                        assert_eq!(pos(&s), to as f64, "{what}, {k} ms: no speed handed over");
                    }
                    None => assert!(got.is_none(), "{what}, {k} ms: done and dropped: {got:?}"),
                }
            }
        }
    }
}
