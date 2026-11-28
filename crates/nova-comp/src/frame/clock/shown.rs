// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When the next frame of each monitor will be on screen, and so the one
//! time a pass of the tickers advances animations to: the nearest of those
//! among the monitors where something moves.
//!
//! One time serves every monitor of a pass. Taken from one monitor only,
//! animations on a faster one stood still between its vblanks — a 144 Hz
//! monitor beside a 60 Hz primary stepped at 60 Hz and drew the same scene
//! two or three times. The nearest frame's time is right for the monitor
//! that draws next; a slower monitor drawing in the same pass shows its
//! animations up to one period of the faster one early, a smaller error
//! than whole periods of standing still. Pure logic: the backend publishes
//! each monitor's pace ([`crate::frame::clock::FrameClock::paces`]).

use super::{pace, Where};
use nova_core::OutputId;
use std::time::{Duration, Instant};

/// One monitor's late drawing as the animations need it: which vblank its
/// next frame will be on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputPace {
    pub id: OutputId,
    pub last_vblank: Option<Instant>,
    pub interval: Duration,
    /// How long before its vblank a frame starts; `None`: at once.
    pub budget: Option<Duration>,
    /// The monitor runs variable refresh ([`pace::plan`]).
    pub variable: bool,
    /// A frame is queued and waits for its vblank.
    pub queued: bool,
    /// The frame held for its time, when one is.
    pub held: Option<pace::Plan>,
}

impl OutputPace {
    /// A monitor of `interval` that has shown nothing yet.
    pub fn new(id: OutputId, interval: Duration) -> Self {
        Self { id, last_vblank: None, interval, budget: None, variable: false, queued: false, held: None }
    }

    /// When its next frame — held, or planned at `now` — will be shown.
    pub fn shown_at(&self, now: Instant) -> Option<Instant> {
        match self.held {
            Some(held) => held.shown_at,
            None => pace::plan(self.last_vblank, self.interval, self.budget, self.queued, self.variable, now).shown_at,
        }
    }
}

/// The time a pass at `now` advances animations to: the nearest next frame
/// of the monitors where something moves (`moving`), or of all of them
/// when something moves everywhere, nothing moves, or none of those
/// monitors is known; `None` without any (headless, nested).
pub fn tick_target<'a>(paces: &[OutputPace], moving: impl IntoIterator<Item = &'a Where>, now: Instant) -> Option<Instant> {
    let mut on: Vec<OutputId> = Vec::new();
    for at in moving {
        match at {
            Where::Everywhere => {
                on.clear();
                break;
            }
            Where::On(outputs) => on.extend(outputs),
        }
    }
    let nearest = |only: &dyn Fn(&OutputPace) -> bool| paces.iter().filter(|p| only(p)).filter_map(|p| p.shown_at(now)).min();
    nearest(&|p| on.is_empty() || on.contains(&p.id)).or_else(|| nearest(&|_| true))
}

/// The first vblank after `now` of the monitors `pick` takes, each in its
/// own phase; `None` where none of them has shown a frame yet. What steps
/// once a frame and wakes for it (the wheel's glide, the voice's and the
/// lock's motions, the hands' halo) wakes on every monitor's vblanks, not
/// the primary's alone: on a 144 Hz monitor beside a 60 Hz primary it
/// stepped at 60 Hz, in the primary's phase (#1628).
pub fn next_vblank(paces: &[OutputPace], pick: impl Fn(&OutputPace) -> bool, now: Instant) -> Option<Instant> {
    paces.iter().filter(|p| pick(p)).filter_map(|p| p.last_vblank.map(|last| pace::next_vblank(last, p.interval, now))).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);
    const HZ60: Duration = Duration::from_nanos(16_666_667);
    const HZ144: Duration = Duration::from_nanos(6_944_444);

    fn two(t0: Instant) -> [OutputPace; 2] {
        let mut a = OutputPace::new(OutputId(1), HZ60);
        let mut b = OutputPace::new(OutputId(2), HZ144);
        a.last_vblank = Some(t0);
        b.last_vblank = Some(t0 + MS);
        a.budget = Some(3 * MS);
        b.budget = Some(2 * MS);
        [a, b]
    }

    /// The passes that draw the monitor `id` over 100 ms (one pass per
    /// frame, at its late draw): the time the clock ticks them to, and the
    /// vblank the frame is shown on.
    fn ticks_for(paces: &mut [OutputPace; 2], id: OutputId, moving: &[Where]) -> Vec<(Instant, Instant)> {
        let mut times = Vec::new();
        let t0 = paces[0].last_vblank.unwrap();
        // The vblank each monitor's queued frame waits for.
        let mut pending: [Option<Instant>; 2] = [None, None];
        let mut now = t0;
        while now < t0 + 100 * MS {
            // The next pass: the earliest late draw of either monitor; one
            // with a frame queued draws its next after that frame's vblank.
            let (i, p) = (0..2)
                .map(|k| {
                    let from = pending[k].map_or(now, |v| v.max(now));
                    (k, pace::plan(pending[k].or(paces[k].last_vblank), paces[k].interval, paces[k].budget, false, false, from))
                })
                .min_by_key(|(_, p)| p.render_at)
                .unwrap();
            assert!(p.render_at >= now, "time goes on");
            now = p.render_at;
            // The vblanks that came by now, as the backend publishes them.
            for k in 0..2 {
                if let Some(v) = pending[k].filter(|&v| v <= now) {
                    paces[k].last_vblank = Some(v);
                    pending[k] = None;
                }
                paces[k].queued = pending[k].is_some();
            }
            let at = tick_target(paces, moving, now).unwrap();
            if paces[i].id == id {
                times.push((at, p.shown_at.unwrap()));
            }
            pending[i] = p.shown_at;
            paces[i].queued = true;
        }
        times
    }

    #[test]
    fn a_fast_monitor_beside_a_slow_primary_ticks_at_its_own_pace() {
        let t0 = Instant::now();
        let fast = OutputId(2);
        let mut paces = two(t0);
        // Something moves on the 144 Hz monitor only: its frames tick to
        // their own vblanks, a period apart, never standing still.
        let times = ticks_for(&mut paces, fast, &[Where::On(vec![fast])]);
        assert!(times.len() >= 13, "{}", times.len());
        assert!(times.iter().all(|(at, shown)| at == shown), "{times:?}");
        assert!(times.windows(2).all(|w| w[1].0 - w[0].0 == HZ144), "{times:?}");
        // Ticked to the primary instead, it stood still between the
        // primary's vblanks: the same time for two or three of its frames.
        let primary_only = &two(t0)[..1];
        assert_eq!(tick_target(primary_only, &[Where::On(vec![fast])], t0 + MS), tick_target(primary_only, &[], t0 + 8 * MS));
    }

    #[test]
    fn what_moves_everywhere_ticks_to_the_nearest_frame() {
        let t0 = Instant::now();
        let fast = ticks_for(&mut two(t0), OutputId(2), &[Where::Everywhere]);
        let slow = ticks_for(&mut two(t0), OutputId(1), &[Where::Everywhere]);
        // The fast monitor's frames are on time; the slow one's at most a
        // fast period early, and each a step on from the last.
        assert!(fast.iter().all(|(at, shown)| at == shown), "{fast:?}");
        assert!(slow.len() >= 5 && slow.windows(2).all(|w| w[1].0 > w[0].0), "never standing still: {slow:?}");
        assert!(slow.iter().all(|&(at, shown)| at <= shown && shown - at < HZ144), "{slow:?}");
    }

    #[test]
    fn moving_on_an_unknown_monitor_ticks_to_any() {
        let t0 = Instant::now();
        let paces = two(t0);
        let at = tick_target(&paces, &[Where::On(vec![OutputId(9)])], t0 + MS / 2);
        assert_eq!(at, tick_target(&paces, &[], t0 + MS / 2));
        assert!(at.is_some());
        assert_eq!(tick_target(&[], &[Where::Everywhere], t0), None, "no monitor known: the time of the wake");
    }

    #[test]
    fn each_monitor_wakes_in_its_own_phase() {
        let t0 = Instant::now();
        let paces = two(t0);
        let fast = |p: &OutputPace| p.id == OutputId(2);
        // From t0 + 2 ms: the 144 Hz monitor's next is at t0 + 1 ms + its period.
        assert_eq!(next_vblank(&paces, fast, t0 + 2 * MS), Some(t0 + MS + HZ144));
        assert_eq!(next_vblank(&paces, |p| p.id == OutputId(1), t0 + 2 * MS), Some(t0 + HZ60));
        // Over a primary period, every monitor's vblank wakes: 60 + 144 a second, not 60.
        let mut at = t0;
        let mut wakes = Vec::new();
        while at < t0 + HZ60 * 60 {
            at = next_vblank(&paces, |_| true, at).unwrap();
            wakes.push(at);
        }
        let on_fast = wakes.iter().filter(|&&w| (w - (t0 + MS)).as_nanos().is_multiple_of(HZ144.as_nanos())).count();
        assert!((143..=145).contains(&on_fast), "{on_fast}");
        assert_eq!(next_vblank(&[OutputPace::new(OutputId(3), HZ60)], |_| true, t0), None, "nothing shown yet");
    }
}
