// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When a surface hears its frame callback: on the vblank that showed its
//! last frame, or — a client too slow for that — right after the late draw.
//!
//! A monitor draws late, its budget before the vblank ([`super::pace`]). A
//! callback on the vblank leaves the client the period less that budget to
//! commit, and its buffer is on screen one period after the commit (KWin
//! [MR 6205](https://invent.kde.org/plasma/kwin/-/merge_requests/6205):
//! callbacks after the draw cost a refresh of latency). A client that takes
//! longer misses the late draw and would wait two periods; it is better
//! served by a callback right after the draw, which gives it the whole
//! period (period + budget less its time).
//!
//! Two rules keep a client to one frame a period, never two:
//! - **A callback answers a drawn commit.** On the vblank a surface hears
//!   only if a draw took its commit (Mutter and KWin answer the frame they
//!   painted). One that committed after the draw waits for the draw that
//!   takes it: a callback before that would let it commit again over a
//!   buffer never shown (live, 2026-10-27: 344 buffers dropped in 30 s).
//! - **Slow and fast with hysteresis.** A surface becomes slow after
//!   [`SLOW_AFTER`] late draws in a row it missed but committed for before
//!   the next vblank (one that drew nothing was idle, not slow); a slow one
//!   tries the vblank again after [`FAST_AFTER`] commits in a row that came
//!   before the vblank, and after each failed try waits twice as long (up to
//!   [`FAST_AFTER_MAX`]).
//!
//! A fast surface hears not on the vblank
//! but [`EARLY_LEAD`] before the late draw ([`Moment::Early`]; the vblank
//! only settles the last frame, [`Moment::Settle`]): it draws with the input
//! that came meanwhile, and an event shows half a period plus the budget
//! after it, not a period and a half (KWin MR 6205's note, Mutter's frame
//! clock). The vblank's rules hold for the early callback as they are.
//!
//! Pure logic, kept per surface by `NovaState::send_frames_at`.

/// Late draws missed in a row before a surface hears after the draw: one
/// miss under load (a busy loop, a client's hiccup) is not a slow client;
/// each costs the client one frame, so three cost three, once.
pub const SLOW_AFTER: u8 = 3;
/// Commits in a row that came before the vblank, from a callback after the
/// draw, before a slow surface tries the vblank again. Such a commit shows
/// the client took less than the time from draw to vblank, not that it
/// would make the next late draw from the vblank: a try that fails costs
/// [`SLOW_AFTER`] frames, so tries are spaced out.
pub const FAST_AFTER: u8 = 8;
/// The longest wait between tries, in such commits (about a second at 120
/// Hz): a client that keeps failing them is tried that often.
pub const FAST_AFTER_MAX: u8 = 128;

/// How long before the late draw a fast surface hears its early callback
/// (FRAME-PACING 5i): its time to draw and commit. The response
/// probe and NovaOS's own apps answer within 0.1–0.5 ms; 2 ms leaves a
/// client four times that. One slower misses the late draw, and after
/// [`SLOW_AFTER`] misses hears after the draw like any slow one — the
/// period it loses is what the experiment is measured for.
pub const EARLY_LEAD: std::time::Duration = std::time::Duration::from_millis(2);

/// The moment callbacks may go out on a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// A queued frame is on screen.
    Vblank,
    /// A queued frame is on screen, and fast surfaces hear later, at
    /// [`Moment::Early`]: the vblank only judges
    /// how the last callback went.
    Settle,
    /// [`EARLY_LEAD`] before the late draw: fast surfaces whose commit a
    /// draw took hear now, as they would on the vblank.
    Early,
    /// A frame that flipped nothing reached the time its vblank would have
    /// had: every waiting surface hears, slow or not, drawn or not, since
    /// no draw may follow for a while.
    Estimated,
    /// A frame was queued, with what each surface committed by now;
    /// `late`: drawn just its budget before its vblank, so what a surface
    /// committed by now is all it could have made.
    Drawn { late: bool },
}

/// One surface's callbacks: whether its commit was drawn, when it heard
/// last, and whether it is too slow to hear on the vblank.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Heed {
    slow: bool,
    /// A draw took its commit; it may hear on the next vblank.
    taken: bool,
    /// When it last heard, until it is judged by that.
    heard: Option<Moment>,
    /// It heard on a vblank and had not committed by the late draw: a miss,
    /// if it commits before the next vblank — idle, if not.
    missed: bool,
    /// Misses in a row (fast), commits before the vblank in a row (slow).
    misses: u8,
    quick: u8,
    /// Commits before the vblank a slow one needs to try it again: 0 is
    /// [`FAST_AFTER`]; doubled by each failed try.
    wait: u8,
    /// It is trying the vblank: a miss now doubles `wait`, a hit resets it.
    trying: bool,
    /// The vblank settled it and it waits for its early callback
    /// ([`Moment::Settle`]): a late draw that comes first answers it.
    settled: bool,
}

impl Heed {
    /// At `moment` on its monitor, the surface `waits` for a callback (it
    /// committed since its last one): does it hear now?
    pub fn hears(&mut self, moment: Moment, waits: bool) -> bool {
        match moment {
            Moment::Vblank | Moment::Estimated => {
                self.judge_vblank(waits);
                self.hear_fast(waits, moment == Moment::Estimated)
            }
            Moment::Settle => {
                self.judge_vblank(waits);
                self.settled = true;
                false
            }
            Moment::Early => {
                self.settled = false;
                self.hear_fast(waits, false)
            }
            Moment::Drawn { late } => {
                // Settled and not yet heard early, a draw came first (a
                // frame drawn sooner than the one its lead was counted
                // from): it hears now, as a slow one, rather than lose the
                // period — its commit was drawn, and nothing judges it.
                let unheard = std::mem::take(&mut self.settled) && waits && self.taken && !self.slow;
                if waits {
                    self.taken = true;
                }
                if late && self.heard == Some(Moment::Vblank) {
                    self.heard = None;
                    if waits {
                        self.misses = 0;
                        if std::mem::take(&mut self.trying) {
                            self.wait = 0;
                        }
                    } else {
                        self.missed = true;
                    }
                }
                let hears = (self.slow && waits) || unheard;
                if hears {
                    self.heard = Some(moment);
                    self.taken = false;
                }
                hears
            }
        }
    }

    /// It would hear at [`Moment::Early`] now: it waits, a draw took its
    /// commit, and it is fast. Early timers waited for these alone until
    /// 2026-10-28 ([`Self::may_hear_early`]); the tests compare.
    #[cfg(test)]
    pub fn hears_early(&self, waits: bool) -> bool {
        waits && self.taken && !self.slow
    }

    /// It may hear at [`Moment::Early`] this period: it waits and is fast —
    /// its commit taken already, or by a draw before its early moment
    /// (then it hears there, after it). Its early timer waits for it.
    pub fn may_hear_early(&self, waits: bool) -> bool {
        waits && !self.slow
    }

    /// A fast surface whose commit a draw took (or any that waits, `all`)
    /// hears now, judged by the next late draw as on the vblank.
    fn hear_fast(&mut self, waits: bool, all: bool) -> bool {
        let hears = waits && (all || (self.taken && !self.slow));
        if hears {
            self.heard = Some(Moment::Vblank);
            self.taken = false;
        }
        hears
    }

    /// What the vblank tells of the last callback.
    fn judge_vblank(&mut self, waits: bool) {
        // Missed the late draw and committed since: a miss. Nothing
        // committed: it only had nothing to draw.
        if std::mem::take(&mut self.missed) && waits && !self.slow {
            self.misses += 1;
            if self.misses >= SLOW_AFTER {
                self.slow = true;
                self.misses = 0;
                self.quick = 0;
                if std::mem::take(&mut self.trying) {
                    self.wait = self.needed().saturating_mul(2).min(FAST_AFTER_MAX);
                }
            }
        }
        // Heard after a draw: committed before the vblank, or not.
        if self.slow && matches!(self.heard, Some(Moment::Drawn { .. })) {
            self.heard = None;
            self.quick = if waits { self.quick.saturating_add(1) } else { 0 };
            if self.quick >= self.needed() {
                self.slow = false;
                self.quick = 0;
                self.trying = true;
            }
        }
    }

    fn needed(&self) -> u8 {
        if self.wait == 0 { FAST_AFTER } else { self.wait }
    }

    /// Too slow for the vblank: it hears right after the draw.
    pub fn slow(&self) -> bool {
        self.slow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATE: Moment = Moment::Drawn { late: true };

    #[test]
    fn a_fast_client_hears_on_the_vblank_once_a_draw_took_its_commit() {
        let mut h = Heed::default();
        assert!(!h.hears(Moment::Vblank, true), "nothing of it drawn yet");
        assert!(!h.hears(LATE, true), "taken by the draw: it hears on the vblank");
        for _ in 0..3 {
            assert!(h.hears(Moment::Vblank, true));
            assert!(!h.hears(LATE, true));
        }
    }

    /// Early callbacks: the vblank settles, the fast surface hears at the
    /// early moment instead, and a miss of the late draw counts as one from
    /// the vblank would; slow surfaces still hear after the draw.
    #[test]
    fn early_callbacks_follow_the_vblanks_rules() {
        let mut h = Heed::default();
        assert!(!h.hears(LATE, true), "taken by the draw");
        assert!(!h.hears(Moment::Settle, true), "the vblank only settles");
        assert!(h.hears(Moment::Early, true), "heard early");
        assert!(!h.hears(Moment::Early, true), "once");
        assert!(!h.hears(LATE, true));
        for _ in 0..SLOW_AFTER {
            assert!(!h.hears(Moment::Settle, true));
            assert!(h.hears(Moment::Early, true));
            assert!(!h.hears(LATE, false), "too slow for the early lead");
            assert!(!h.hears(Moment::Settle, true));
            assert!(!h.hears(Moment::Early, true), "committed after the draw: not drawn yet");
            assert!(!h.hears(LATE, true) || h.slow());
        }
        assert!(h.slow(), "missed the late draw thrice: slow");
        assert!(!h.hears(Moment::Settle, true));
        assert!(!h.hears(Moment::Early, true), "slow: not early");
        assert!(h.hears(LATE, true), "after the draw");
    }

    /// A late draw that comes before a fast surface's early moment (a frame
    /// drawn sooner than planned) answers it after the draw instead: it
    /// keeps a frame a period and is not judged for it. On the vblank,
    /// without early callbacks, nothing changes.
    #[test]
    fn a_draw_before_its_early_moment_answers_it_after_the_draw() {
        let mut h = Heed::default();
        assert!(!h.hears(LATE, true), "taken by the draw");
        assert!(!h.hears(Moment::Settle, true));
        assert!(h.hears(LATE, true), "the draw came first: heard after it");
        assert!(!h.slow(), "not judged a miss");
        assert!(!h.hears(Moment::Early, true), "once: its early moment finds it heard");
        assert!(!h.hears(LATE, true), "its next commit, taken by the next draw");
        assert!(!h.hears(Moment::Settle, true));
        assert!(h.hears(Moment::Early, true), "the next period, early as before");
        // Without early callbacks: a fast surface that waits at a draw it did not hear before keeps to the vblank.
        let mut v = Heed::default();
        assert!(!v.hears(LATE, true));
        assert!(v.hears(Moment::Vblank, true));
        assert!(!v.hears(LATE, true));
        assert!(!v.hears(LATE, true), "no Settle: nothing new");
    }

    #[test]
    fn a_commit_after_the_draw_waits_for_the_draw_that_takes_it() {
        let mut h = Heed::default();
        assert!(!h.hears(LATE, true));
        assert!(h.hears(Moment::Vblank, true));
        assert!(!h.hears(LATE, false), "not committed by the late draw");
        // It committed before the vblank: its buffer is not drawn, so no
        // callback — another commit now would throw that buffer away.
        assert!(!h.hears(Moment::Vblank, true));
        assert!(!h.hears(LATE, true), "taken now, and still fast");
        assert!(h.hears(Moment::Vblank, true), "one callback for one drawn frame");
        assert!(!h.slow(), "one miss is not a slow client");
    }

    #[test]
    fn three_misses_in_a_row_make_a_slow_client_that_hears_after_the_draw() {
        let mut h = Heed::default();
        assert!(!h.hears(LATE, true));
        for i in 0..SLOW_AFTER {
            assert!(!h.slow(), "{i} misses");
            assert!(h.hears(Moment::Vblank, true));
            assert!(!h.hears(LATE, false));
            assert!(!h.hears(Moment::Vblank, true), "committed late: not drawn yet");
            assert!(!h.hears(LATE, true) || h.slow());
        }
        assert!(h.slow());
        // Slow: never on the vblank, once after each draw that took its commit.
        assert!(!h.hears(Moment::Vblank, true));
        assert!(h.hears(LATE, true));
    }

    #[test]
    fn a_slow_client_that_speeds_up_tries_the_vblank_after_eight_quick_commits() {
        let mut h = Heed { slow: true, ..Heed::default() };
        for i in 0..FAST_AFTER {
            assert!(h.slow(), "{i}");
            assert!(h.hears(LATE, true), "after the draw");
            assert!(!h.hears(Moment::Vblank, true), "committed before the vblank: not drawn yet");
        }
        assert!(!h.slow(), "tries the vblank");
        // It makes the late draws: it stays.
        assert!(!h.hears(LATE, true));
        for _ in 0..20 {
            assert!(h.hears(Moment::Vblank, true));
            assert!(!h.hears(LATE, true));
        }
        assert_eq!(h.wait, 0, "a hit forgets the failed tries");
    }

    #[test]
    fn a_failed_try_waits_twice_as_long_for_the_next() {
        let mut h = Heed { slow: true, ..Heed::default() };
        let mut tries = Vec::new();
        let mut since = 0u32;
        for _ in 0..2000 {
            since += 1;
            if h.slow() {
                // After the draw, committing before the vblank.
                h.hears(LATE, true);
                h.hears(Moment::Vblank, true);
                if !h.slow() {
                    tries.push(since);
                    since = 0;
                }
            } else {
                // On the vblank it misses the late draw every time.
                h.hears(Moment::Vblank, true);
                h.hears(LATE, false);
                h.hears(LATE, true);
            }
        }
        assert!(tries.len() >= 4, "{tries:?}");
        assert!(tries.windows(2).all(|w| w[1] >= w[0]), "spaced out more and more: {tries:?}");
        assert!(*tries.last().unwrap() >= u32::from(FAST_AFTER_MAX), "{tries:?}");
    }

    #[test]
    fn a_client_with_nothing_to_draw_is_not_slow() {
        let mut h = Heed::default();
        assert!(!h.hears(LATE, true));
        for _ in 0..10 {
            assert!(h.hears(Moment::Vblank, true));
            assert!(!h.hears(LATE, false), "it drew nothing");
            assert!(!h.hears(Moment::Vblank, false), "nor since");
            assert!(!h.hears(LATE, true), "drew again some time later");
        }
        assert!(!h.slow());
    }

    #[test]
    fn a_draw_at_once_judges_nobody_but_takes_commits() {
        let mut h = Heed::default();
        assert!(!h.hears(Moment::Drawn { late: false }, true));
        assert!(h.hears(Moment::Vblank, true));
        assert!(!h.hears(Moment::Drawn { late: false }, false), "no time to commit");
        assert!(!h.hears(LATE, true), "judged by the late draw: in time");
        assert!(h.hears(Moment::Vblank, true));
    }

    #[test]
    fn everyone_waiting_hears_on_an_estimated_vblank() {
        // No draw may follow a frame that flipped nothing: drawn or not,
        // slow or not, nobody waits for one.
        let mut h = Heed { slow: true, ..Heed::default() };
        assert!(!h.hears(Moment::Vblank, true));
        assert!(h.hears(Moment::Estimated, true));
        assert!(!h.hears(Moment::Estimated, false), "nothing to hear without a commit");
        let mut fresh = Heed::default();
        assert!(fresh.hears(Moment::Estimated, true));
    }

    /// A client in the simulation: its surface, how long it takes from a
    /// callback to its commit, and what became of its commits.
    struct Client {
        heed: Heed,
        took: fn(u32) -> std::time::Duration,
        frames: u32,
        /// Its commit to come, and the one made since its last callback.
        next: Option<std::time::Instant>,
        committed: Option<std::time::Instant>,
        /// The commit not yet taken by a draw.
        undrawn: Option<std::time::Instant>,
        dropped: u32,
        latency: Vec<std::time::Duration>,
    }

    impl Client {
        fn new(took: fn(u32) -> std::time::Duration) -> Self {
            Self { heed: Heed::default(), took, frames: 0, next: None, committed: None, undrawn: None, dropped: 0, latency: Vec::new() }
        }

        /// Commits made by `at`.
        fn commit_by(&mut self, at: std::time::Instant) {
            if let Some(c) = self.next.filter(|&c| c <= at) {
                self.next = None;
                self.committed = Some(c);
                if self.undrawn.replace(c).is_some() {
                    self.dropped += 1;
                }
            }
        }

        fn hear(&mut self, moment: Moment, at: std::time::Instant) {
            if self.heed.hears(moment, self.committed.is_some()) {
                self.committed = None;
                assert!(self.next.is_none(), "one callback for one commit");
                self.next = Some(at + (self.took)(self.frames));
                self.frames += 1;
            }
        }
    }

    /// 6 000 periods at 120 Hz: a fast client (0.1 ms), a second one that
    /// takes 1 ms and 7 ms by turns, the compositor's frames 0.5–2 ms and
    /// 3–6.5 ms by turns (budget capped: the clients' window counts), the
    /// clients hearing 0.05 ms after the vblank and 0.5 ms after the draw.
    fn two_clients() -> [Client; 2] {
        use crate::frame::clock::pace::Pace;
        use std::time::{Duration, Instant};
        const P: Duration = Duration::from_nanos(8_333_333);
        let ms = Duration::from_millis(1);
        let t0 = Instant::now();
        let mut clients = [Client::new(|_| Duration::from_micros(100)), Client::new(|i| Duration::from_millis(if i % 2 == 0 { 1 } else { 7 }))];
        for c in &mut clients {
            c.next = Some(t0);
        }
        let mut pace = Pace::default();
        let mut vblank = t0;
        let mut seed = 5u64;
        let mut rand = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        for k in 0..6000u32 {
            for c in &mut clients {
                c.commit_by(vblank);
                c.hear(Moment::Vblank, vblank + ms / 20);
            }
            pace.called(vblank + ms / 20);
            let p = pace.plan(Some(vblank), P, false, vblank);
            pace.release();
            let cost = if k % 2 == 0 { ms / 2 + ms.mul_f64(1.5 * rand()) } else { 3 * ms + ms.mul_f64(3.5 * rand()) };
            let ready = p.render_at + cost;
            let aimed = p.shown_at.unwrap();
            let shown = if ready + ms * 4 / 10 <= aimed { aimed } else { aimed + P };
            for c in &mut clients {
                c.commit_by(p.render_at);
                if let Some(commit) = c.undrawn.take() {
                    c.latency.push(shown - commit);
                }
                c.hear(Moment::Drawn { late: p.late }, p.render_at + ms / 2);
            }
            let frame = pace.queued(p);
            pace.learn(frame, cost, ready);
            pace.ready(frame, ready);
            pace.presented(shown, P, false);
            vblank = shown;
        }
        clients
    }

    #[test]
    fn a_fast_client_beside_a_slow_one_keeps_its_period_and_drops_nothing() {
        use std::time::Duration;
        let [fast, slow] = two_clients();
        let p = Duration::from_nanos(8_333_333);
        assert_eq!(fast.dropped, 0, "no buffer of the fast client thrown away");
        assert_eq!(slow.dropped, 0, "nor of the other");
        let mut l = fast.latency.clone();
        l.sort();
        assert!(l.len() > 5900, "a frame a period: {}", l.len());
        // P − r, less the 0.05 ms it hears after the vblank's stamp.
        assert_eq!(l[l.len() / 2], p - Duration::from_micros(150), "P − r");
        let late = l.iter().filter(|&&d| d > p).count();
        assert!(late * 1000 <= l.len(), "at most 0.1 % a period late: {late}");
        assert!(!fast.heed.slow(), "the fast one stays on the vblank");
        // The other one's frames: none lost, at least one every other period.
        assert!(slow.latency.len() > 3000, "{}", slow.latency.len());
    }

    /// Event → screen for a client that draws on its callback (0.2 ms to
    /// commit) with the input it has, at 120 Hz with a late draw 3.4 ms
    /// before each vblank (the live budget, 2026-10-28): input every 2.7 ms.
    /// Callbacks on the vblank: an event waits for the next one, then a
    /// period — P/2 + P on average. Early ones ([`EARLY_LEAD`] before the
    /// draw): P/2 + budget + lead. The client keeps a frame a period.
    fn event_to_screen(early: Option<std::time::Duration>) -> (std::time::Duration, std::time::Duration, u32) {
        use std::time::{Duration, Instant};
        const P: Duration = Duration::from_nanos(8_333_333);
        let (budget, took) = (Duration::from_micros(3400), Duration::from_micros(200));
        let t0 = Instant::now();
        let mut heed = Heed::default();
        // It answers every callback in time: it always waits for the next.
        let committed = true;
        // (callback time, when its frame was shown)
        let mut answered: Vec<(Instant, Instant)> = Vec::new();
        let mut frames = 0;
        for k in 0..2000u32 {
            let v = t0 + P * k;
            let draw = v + P - budget;
            let heard_at = if let Some(lead) = early {
                assert!(!heed.hears(Moment::Settle, committed));
                draw - lead
            } else {
                v + Duration::from_micros(50)
            };
            let moment = if early.is_some() { Moment::Early } else { Moment::Vblank };
            if heed.hears(moment, committed) {
                // Its commit makes this period's draw: shown on the next vblank.
                assert!(heard_at + took <= draw);
                answered.push((heard_at, v + P));
                frames += 1;
            }
            assert!(!heed.hears(Moment::Drawn { late: true }, committed));
        }
        let mut lat: Vec<Duration> = Vec::new();
        let mut t = t0 + P * 2;
        while t < t0 + P * 1990 {
            let (_, shown) = answered.iter().find(|(c, _)| *c >= t).copied().unwrap();
            lat.push(shown - t);
            t += Duration::from_micros(2700);
        }
        lat.sort();
        (lat.iter().sum::<Duration>() / lat.len() as u32, lat[lat.len() / 2], frames)
    }

    #[test]
    fn early_callbacks_show_an_event_a_period_sooner_on_average() {
        use std::time::Duration;
        let p = Duration::from_nanos(8_333_333);
        let (vblank_avg, _, vblank_frames) = event_to_screen(None);
        let (early_avg, early_p50, early_frames) = event_to_screen(Some(EARLY_LEAD));
        assert!(vblank_frames >= 1990 && early_frames >= 1990, "a frame a period: {vblank_frames}, {early_frames}");
        assert!((vblank_avg.as_secs_f64() - (p / 2 + p).as_secs_f64()).abs() < 0.0006, "on the vblank P/2 + P: {vblank_avg:?}");
        let expect = p / 2 + Duration::from_micros(3400) + EARLY_LEAD;
        assert!((early_avg.as_secs_f64() - expect.as_secs_f64()).abs() < 0.0006, "early P/2 + budget + lead: {early_avg:?}");
        assert!(early_p50 < Duration::from_micros(10_200), "p50 {early_p50:?}");
        assert!(vblank_avg - early_avg > Duration::from_millis(2), "{vblank_avg:?} → {early_avg:?}");
    }

    /// The lead by the client's own time (0.2 ms to commit, measured, and
    /// [`crate::frame::clock::client_time::LEAD_MARGIN`]) instead of the
    /// fixed 2 ms: P/2 + budget + 0.7 ms — within the 8.4 ms aimed at.
    #[test]
    fn a_lead_by_the_clients_time_shows_an_event_within_a_period() {
        use crate::frame::clock::client_time::LEAD_MARGIN;
        use std::time::Duration;
        let (fixed, _, _) = event_to_screen(Some(EARLY_LEAD));
        let lead = Duration::from_micros(200) + LEAD_MARGIN;
        let (own, p50, frames) = event_to_screen(Some(lead));
        assert!(frames >= 1990, "a frame a period: {frames}");
        assert!(own + Duration::from_millis(1) < fixed, "{fixed:?} → {own:?}");
        assert!(p50 <= Duration::from_micros(8_400), "p50 {p50:?}");
    }
}
