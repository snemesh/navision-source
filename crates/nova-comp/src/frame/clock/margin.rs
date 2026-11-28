// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The margin a late frame keeps between being ready (the GPU's fence, or
//! queued if later) and its vblank's stamp: the vblank interval itself,
//! from the mode's timings — the stamp a page flip carries is the interval's
//! end, and the kernel must take the commit before its start — and the
//! kernel's tail, how long after a frame is ready it takes the commit,
//! learned from where frames landed (`docs/FRAME-PACING.md`).
//!
//! The tail is never seen directly: a frame on time only says the kernel
//! needed no more than its slack, a missed one that it needed more. So it
//! rises at once on a miss of a frame that had its whole budget and took
//! no more than its journal's edge (ready that long before the interval
//! started) to past that slack, and falls slowly while frames make it,
//! probing for a smaller one — but for a minute not below what a miss
//! proved (KWin's commit-thread margin: up by the whole lateness, down by a
//! tenth). Which misses are the kernel's is the caller's call
//! ([`super::pace::Pace::presented`]): a frame beyond its edge or given less
//! than its budget is not. With variable refresh a flip later than planned
//! measures nothing: the monitor paces itself too (live, 2026-10-27: the
//! tail learnt from such waits reached its cap with no frame missed).
//!
//! Where the driver hands out no fence, the GPU's time after the queue is
//! unseen too and a third part keeps it, learnt from blind frames' landings
//! ([`Blind`], #1628); elsewhere it stays nothing.

use super::blind::Blind;
use std::time::{Duration, Instant};

/// The vblank interval where the mode's timings are unknown (the winit
/// window, tests): what CTA and CVT timings give at 60–120 Hz is 0.3–0.6 ms.
pub const VBLANK_UNKNOWN: Duration = Duration::from_micros(500);
/// The tail before anything was learned. KWin and Mutter keep 1 ms for
/// commit plus scheduling (`KWIN_DRM_OVERRIDE_SAFETY_MARGIN`,
/// `clutter_max_render_time_constant_us`); the scheduling part is in our
/// journal already (it counts from the planned start), so half of it: every
/// microsecond here is taken from the clients' time after the vblank, and a
/// kernel slower than this shows itself by a miss in the first seconds.
pub const TAIL_START: Duration = Duration::from_micros(500);
/// How low the tail falls when no miss says otherwise: the kernel's commit
/// worker still has to be scheduled after the fence and program the plane.
const TAIL_FLOOR: Duration = Duration::from_micros(250);
/// How far past a missed frame's slack the tail goes: the miss says the
/// kernel needed more than the slack, not how much more. A quarter
/// millisecond reaches a tail of 3 ms from the start in a handful of misses.
const TAIL_STEP: Duration = Duration::from_micros(250);
/// How long a raised tail holds before it falls: a hitch of the kernel
/// every few seconds keeps it up.
const TAIL_HOLD: Duration = Duration::from_secs(10);
/// How long what a landing proved the kernel needed at least stays the
/// floor of the fall: probing below it would only miss again. A minute
/// forgets a kernel that was busy then (another monitor's modeset, a
/// suspend) without probing the same bound every few seconds.
const PROVEN_HOLD: Duration = Duration::from_secs(60);
/// How fast it falls after that, per second of frames: 0.05 ms, so a tail
/// one millisecond too wide costs latency for 20 s, and the probe below the
/// real one costs one late frame per hold and fall — under 0.1 % at 120 Hz.
const TAIL_FALL_PER_SEC: Duration = Duration::from_micros(50);
/// The fall counts time between judged frames up to this: a monitor idle
/// for a minute has not shown that a smaller tail would do.
const JUDGED_GAP: Duration = Duration::from_millis(100);
/// The most the tail grows to, as a share of the period: Mutter caps its
/// dynamic margin at a quarter. More than that is not the kernel taking a
/// commit but a stall, and budgeting it for every frame would take it from
/// every client's time after the vblank.
const TAIL_CAP_OF_PERIOD: u32 = 4;

/// The margin of one monitor's late frames ([`Margin::get`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Margin {
    vblank: Duration,
    tail: Duration,
    /// The last rise, or the first judged frame: the fall waits [`TAIL_HOLD`] after it.
    raised_at: Option<Instant>,
    judged_at: Option<Instant>,
    /// What a landing proved the kernel needed at least, and when
    /// ([`PROVEN_HOLD`]): the tail does not fall below it.
    proven: Option<(Duration, Instant)>,
    /// The GPU's unseen time of frames without a fence ([`Blind`]).
    blind: Blind,
}

impl Default for Margin {
    fn default() -> Self {
        Self::new(VBLANK_UNKNOWN)
    }
}

impl Margin {
    /// A monitor whose vblank interval lasts `vblank` (see [`vblank_of`]).
    pub fn new(vblank: Duration) -> Self {
        Self { vblank, tail: TAIL_START, raised_at: None, judged_at: None, proven: None, blind: Blind::default() }
    }

    /// The time kept between a frame being ready (queued, for a frame
    /// without a fence) and its vblank's stamp.
    pub fn get(&self) -> Duration {
        self.vblank + self.tail + self.blind.get()
    }

    /// A frame without a fence missed its vblank, planned with its whole
    /// budget: it had `had` from its start, of which `cost` was its
    /// measured (CPU) time ([`Blind::missed`]). The kernel's tail learns
    /// nothing: whether the GPU or the kernel was slow is unseen.
    pub fn blind_missed(&mut self, had: Duration, cost: Duration, interval: Duration, at: Instant) {
        let base = cost + self.vblank + self.tail;
        self.blind.missed(had, base, interval, at);
        self.judged_at = Some(at);
    }

    #[cfg(test)]
    pub fn tail(&self) -> Duration {
        self.tail
    }

    /// A frame ready at `ready` and meant for the vblank stamped `aimed`:
    /// how long before the interval started it was ready, in ms. Negative:
    /// after (it could not make it, whatever the kernel's tail).
    pub fn slack_ms(&self, aimed: Instant, ready: Instant) -> f64 {
        signed_ms(aimed.checked_sub(self.vblank).unwrap_or(aimed), ready)
    }

    /// A late-drawn frame made its vblank: the tail may fall.
    pub fn on_time(&mut self, at: Instant) {
        self.blind.on_time(at);
        if self.raised_at.is_none() {
            self.raised_at = Some(at);
        }
        self.fall(at);
        self.judged_at = Some(at);
    }

    /// A late-drawn frame that had its whole budget and took no more than
    /// its journal's edge missed its vblank, ready `slack_ms` before the
    /// interval started ([`Self::slack_ms`]): the kernel needed more than
    /// that. The tail rises past it by [`TAIL_STEP`] and does not fall
    /// below it for [`PROVEN_HOLD`]. `None`: when it was ready is unknown
    /// (its fence not heard by the vblank), and the tail rises by a step.
    pub fn missed(&mut self, slack_ms: Option<f64>, interval: Duration, at: Instant) {
        let cap = interval / TAIL_CAP_OF_PERIOD;
        let need = match slack_ms {
            Some(slack) => {
                let proof = Duration::from_secs_f64(slack.max(0.0) / 1000.0).min(cap);
                let kept = self.proven.filter(|&(p, when)| p >= proof && at < when + PROVEN_HOLD);
                self.proven = Some(kept.unwrap_or((proof, at)));
                proof + TAIL_STEP
            }
            None => self.tail + TAIL_STEP,
        };
        self.tail = self.tail.max(need.min(cap));
        self.raised_at = Some(at);
        self.judged_at = Some(at);
    }

    fn fall(&mut self, at: Instant) {
        let (Some(raised), Some(judged)) = (self.raised_at, self.judged_at) else { return };
        let from = judged.max(raised + TAIL_HOLD);
        if at > from {
            let fell = TAIL_FALL_PER_SEC.mul_f64((at - from).min(JUDGED_GAP).as_secs_f64());
            let proven = self.proven.filter(|&(_, when)| at < when + PROVEN_HOLD).map_or(Duration::ZERO, |(p, _)| p);
            self.tail = self.tail.saturating_sub(fell).max(TAIL_FLOOR.max(proven).min(self.tail));
        }
    }
}

impl std::fmt::Display for Margin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "margin {:.2} (vblank {:.2} tail {:.2}", ms(self.get()), ms(self.vblank), ms(self.tail))?;
        // Only where frames have no fence: «blind» and its misses in a row.
        if !self.blind.get().is_zero() {
            write!(f, " blind {:.2} run {}", ms(self.blind.get()), self.blind.run())?;
        }
        write!(f, ") ms")
    }
}

/// How long a mode's vblank interval lasts: its blank lines
/// (`vtotal − vdisplay`) times the time of a line (`htotal / clock`, the
/// clock in kHz) — Mutter's `meta_calculate_mode_vblank_duration_us`.
/// `None` for timings that make no sense.
pub fn vblank_of(vdisplay: u16, vtotal: u16, htotal: u16, clock_khz: u32) -> Option<Duration> {
    let lines = u64::from(vtotal.checked_sub(vdisplay).filter(|&l| l > 0)?);
    let clock = u64::from(clock_khz).checked_mul(1000).filter(|&c| c > 0)?;
    Some(Duration::from_nanos(lines * u64::from(htotal) * 1_000_000_000 / clock))
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// `a − b` in ms, signed.
fn signed_ms(a: Instant, b: Instant) -> f64 {
    if a >= b { ms(a - b) } else { -ms(b - a) }
}

#[cfg(test)]
mod tests {
    use super::super::pace::{capped, Pace};
    use super::*;

    const HZ120: Duration = Duration::from_nanos(8_333_333);
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn the_vblank_interval_comes_from_the_timings() {
        // CTA-861 3840x2160@120 (VIC 118): 90 blank lines of 4400 pixels at 1188 MHz.
        let v = vblank_of(2160, 2250, 4400, 1_188_000).unwrap();
        assert!((v.as_secs_f64() * 1e6 - 333.3).abs() < 1.0, "{v:?}");
        // CEA 1920x1080@60: 45 lines of 2200 at 148.5 MHz.
        let v = vblank_of(1080, 1125, 2200, 148_500).unwrap();
        assert!((v.as_secs_f64() * 1e6 - 666.7).abs() < 1.0, "{v:?}");
        assert_eq!(vblank_of(1080, 1080, 2200, 148_500), None);
        assert_eq!(vblank_of(1080, 1125, 2200, 0), None);
        assert_eq!(Margin::default().get(), VBLANK_UNKNOWN + TAIL_START);
    }

    #[test]
    fn a_kernels_miss_raises_the_tail_past_its_slack() {
        let t0 = Instant::now();
        let mut m = Margin::new(MS / 3);
        m.on_time(t0);
        assert_eq!(m.tail(), TAIL_START);
        // Ready 1.5 ms before the interval and still missed: the kernel needed more.
        m.missed(Some(1.5), HZ120, t0 + HZ120);
        assert_eq!(m.tail(), Duration::from_micros(1750));
        // Ready time unseen: a step.
        m.missed(None, HZ120, t0 + HZ120 * 2);
        assert_eq!(m.tail(), 2 * MS);
        // A smaller proof lowers nothing.
        m.missed(Some(0.2), HZ120, t0 + HZ120 * 3);
        assert_eq!(m.tail(), 2 * MS);
        // Capped at a quarter period.
        m.missed(Some(6.0), HZ120, t0 + HZ120 * 4);
        assert_eq!(m.tail(), HZ120 / 4);
    }

    /// Frames on time, one a period from `at`, for `secs` seconds.
    fn on_time(m: &mut Margin, at: &mut Instant, secs: u32) {
        for _ in 0..120 * secs {
            *at += HZ120;
            m.on_time(*at);
        }
    }

    #[test]
    fn the_tail_holds_falls_to_what_was_proven_and_below_after_a_minute() {
        let t0 = Instant::now();
        let mut m = Margin::new(MS / 3);
        m.missed(Some(1.75), HZ120, t0);
        assert_eq!(m.tail(), 2 * MS);
        let mut at = t0;
        on_time(&mut m, &mut at, 9);
        assert_eq!(m.tail(), 2 * MS, "held for ten seconds");
        on_time(&mut m, &mut at, 11);
        assert_eq!(m.tail(), MS * 7 / 4, "fell by 0.05 ms a second, to what the miss proved");
        on_time(&mut m, &mut at, 40);
        assert_eq!(m.tail(), MS * 7 / 4, "for a minute");
        on_time(&mut m, &mut at, 10);
        let fell = MS * 7 / 4 - m.tail();
        assert!(fell > MS * 4 / 10 && fell < MS * 6 / 10, "then on: {fell:?}");
        on_time(&mut m, &mut at, 60);
        assert_eq!(m.tail(), TAIL_FLOOR, "down to the floor, not below");
    }

    #[test]
    fn an_idle_minute_proves_nothing() {
        let t0 = Instant::now();
        let mut m = Margin::new(MS / 3);
        let mut at = t0;
        on_time(&mut m, &mut at, 12);
        let before = m.tail();
        assert!(before < TAIL_START, "falling: {before:?}");
        m.on_time(at + Duration::from_secs(60));
        assert!(before - m.tail() <= TAIL_FALL_PER_SEC / 10 + Duration::from_nanos(10), "a tenth of a second's fall");
    }

    /// A monitor, its kernel and a client, simulated ([`run`]).
    struct Sim {
        interval: Duration,
        vblank: Duration,
        variable: bool,
        /// What frame `i` takes, from a number in 0..1.
        took: fn(u32, f64) -> Duration,
        /// The kernel's tail of a frame, from a number in 0..1.
        tail: fn(f64) -> Duration,
        /// How long after its callback on the vblank the client commits.
        client: fn(f64) -> Duration,
        frames: u32,
    }

    /// What came of it: the compositor's frames that missed their vblank
    /// (fixed rate) or waited for (variable), the client's commits that
    /// missed the late draw of their period, frames planned capped, the
    /// longest wait, and per frame its budget and tail.
    #[derive(Default)]
    struct Outcome {
        late: u32,
        client_late: u32,
        capped: u32,
        longest_wait: Duration,
        budgets: Vec<Duration>,
        tails: Vec<Duration>,
        capped_at: Vec<bool>,
    }

    impl Outcome {
        fn capped_after(&self, frame: usize) -> usize {
            self.capped_at[frame..].iter().filter(|&&c| c).count()
        }
    }

    /// Frames drawn late, each ready when its fence signals; the kernel
    /// takes the commit the sim's tail after that, and the flip is on its
    /// vblank when that is before the interval starts. With variable
    /// refresh the monitor waits for it instead, and shows it the interval
    /// after it was taken. A client commits the sim's time after each
    /// vblank, and makes the frame when that is before the draw.
    fn run(sim: Sim) -> Outcome {
        let t0 = Instant::now();
        let mut pace = Pace::new(sim.vblank);
        // The margin's runs: frames by the edge of their time, so what is
        // learnt is the margin's.
        let mut vblank = t0;
        let mut seed = 7u64;
        let mut rand = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        let mut out = Outcome::default();
        for i in 0..sim.frames {
            let took = (sim.took)(i, rand());
            let commit = vblank + (sim.client)(rand());
            let budget = pace.budget();
            let p = pace.plan(Some(vblank), sim.interval, sim.variable, vblank + MS / 20);
            pace.release();
            assert!(p.late || i == 0, "drawn late once measured: {p:?}");
            out.capped += u32::from(capped(budget, sim.interval));
            out.capped_at.push(capped(budget, sim.interval));
            out.client_late += u32::from(i > 0 && commit > p.render_at);
            out.budgets.push(budget.unwrap_or_default());
            out.tails.push(pace.margin.tail());
            let ready = p.render_at + took;
            // As the backend does: queued, then its fence heard.
            let frame = pace.queued(p);
            pace.learn(frame, took, ready);
            pace.ready(frame, ready);
            let aimed = p.shown_at.unwrap();
            let taken = ready + (sim.tail)(rand());
            let shown = if sim.variable {
                aimed.max(taken + sim.vblank)
            } else {
                let mut shown = aimed;
                while taken > shown - sim.vblank {
                    shown += sim.interval;
                }
                shown
            };
            if shown > aimed + Duration::from_micros(100) {
                out.late += 1;
                out.longest_wait = out.longest_wait.max(shown - aimed);
            }
            pace.presented(shown, sim.interval, false);
            vblank = shown;
        }
        out
    }

    fn median(v: &[Duration]) -> Duration {
        let mut v = v.to_vec();
        v.sort();
        v[v.len() / 2]
    }

    fn told(o: &Outcome) -> String {
        let half = o.budgets.len() / 2;
        format!(
            "late {} client late {} capped {} longest {:?}, second half: budget {:?} tail {:?}",
            o.late,
            o.client_late,
            o.capped,
            o.longest_wait,
            median(&o.budgets[half..]),
            median(&o.tails[half..])
        )
    }

    /// Ten minutes at 120 Hz (or as many frames at 60).
    const FRAMES: u32 = 120 * 600;
    /// CTA 4K at 120 Hz.
    const VBLANK_4K120: Duration = Duration::from_nanos(333_333);

    /// Frames of the iGPU at 4K: 2.6–3.4 ms, every 97th `hitch`.
    fn igpu(i: u32, r: f64, hitch: Duration) -> Duration {
        if i.is_multiple_of(97) { hitch } else { MS * 26 / 10 + MS.mul_f64(0.8 * r) }
    }

    #[test]
    fn a_client_waking_late_keeps_its_window_beside_a_quick_kernel() {
        // Frames 0.5–4 ms, a kernel with no tail to speak of, a client that
        // commits 0.5–3 ms after its callback (a loaded machine): the
        // budget is the edge and a little, never capped, and the client
        // makes the late draw of its period.
        let o = run(Sim {
            interval: HZ120,
            vblank: VBLANK_4K120,
            variable: false,
            took: |_, r| MS / 2 + MS.mul_f64(3.5 * r),
            tail: |r| MS.mul_f64(0.05 * r),
            client: |r| MS / 2 + MS.mul_f64(2.5 * r),
            frames: FRAMES,
        });
        assert_eq!(o.capped, 0, "{}", told(&o));
        assert!(o.late * 1000 <= FRAMES && o.client_late * 1000 <= FRAMES, "at most 0.1 % missed: {}", told(&o));
        assert!(o.budgets.iter().skip(1).all(|&b| b <= 4 * MS + VBLANK_4K120 + TAIL_START), "the edge, the interval, the tail: {}", told(&o));
    }

    #[test]
    fn a_quick_kernel_narrows_the_margin() {
        let o = run(Sim {
            interval: HZ120,
            vblank: VBLANK_4K120,
            variable: false,
            took: |i, r| igpu(i, r, 5 * MS),
            tail: |r| MS * 3 / 10 + MS.mul_f64(0.3 * r),
            client: |_| MS / 10,
            frames: FRAMES,
        });
        assert!(o.late * 1000 <= FRAMES, "at most 0.1 % missed: {}", told(&o));
        let half = o.tails.len() / 2;
        let tail = median(&o.tails[half..]);
        assert!(tail <= MS * 8 / 10, "about the kernel's: {}", told(&o));
        assert!(median(&o.budgets[half..]) < 5 * MS + MS * 3 / 2 - MS / 4, "narrower than the old constant margin: {}", told(&o));
    }

    #[test]
    fn a_slow_kernel_widens_it_to_what_it_takes() {
        // Uniform 0.3–1.9 ms (under the cap of a quarter period), hitches
        // of 4 ms: 4 + 0.33 + 1.9 fits in a period less the clients' window.
        let o = run(Sim {
            interval: HZ120,
            vblank: VBLANK_4K120,
            variable: false,
            took: |i, r| igpu(i, r, 4 * MS),
            tail: |r| MS * 3 / 10 + MS.mul_f64(1.6 * r),
            client: |_| MS / 10,
            frames: FRAMES,
        });
        assert!(o.late * 1000 <= FRAMES, "at most 0.1 % missed: {}", told(&o));
        let half = o.tails.len() / 2;
        let tail = median(&o.tails[half..]);
        assert!(tail >= MS * 15 / 10 && tail <= HZ120 / 4, "about the kernel's worst: {}", told(&o));
    }

    #[test]
    fn sixty_hertz_has_its_own_interval() {
        let o = run(Sim {
            interval: HZ120 * 2,
            vblank: MS * 2 / 3,
            variable: false,
            took: |i, r| igpu(i, r, 5 * MS),
            tail: |r| MS * 3 / 10 + MS.mul_f64(1.2 * r),
            client: |_| MS / 10,
            frames: FRAMES / 2,
        });
        assert!(o.late * 1000 <= FRAMES / 2, "at most 0.1 % missed: {}", told(&o));
        let half = o.budgets.len() / 2;
        assert!(median(&o.budgets[half..]) <= 5 * MS + MS * 2 / 3 + MS * 15 / 10 + MS / 2, "not wider than it needs: {}", told(&o));
    }

    #[test]
    fn frames_too_heavy_for_the_period_teach_the_margin_nothing() {
        // A minute of 6.5–7.5 ms frames (the budget capped, every frame
        // given a period less the clients' window, many missing), then
        // frames of 0.5–3 ms: the tail never learnt from the capped misses,
        // and the budget comes back to the edge and a little.
        let o = run(Sim {
            interval: HZ120,
            vblank: VBLANK_4K120,
            variable: false,
            took: |i, r| if i < 120 * 60 { MS * 65 / 10 + MS.mul_f64(r) } else { MS / 2 + MS.mul_f64(2.5 * r) },
            tail: |r| MS * 3 / 10 + MS.mul_f64(0.2 * r),
            client: |_| MS / 10,
            frames: 120 * 180,
        });
        // The kernel's 0.5 ms at most, a step past it: no more, though
        // thousands of capped frames missed.
        assert!(o.tails.iter().all(|&t| t <= MS / 2 + TAIL_STEP), "{}", told(&o));
        let calm = &o.budgets[120 * 150..];
        assert!(calm.iter().all(|&b| b <= 3 * MS + VBLANK_4K120 + MS / 2 + TAIL_STEP), "back to the edge and the kernel's: {}", told(&o));
        assert_eq!(o.capped_after(120 * 70), 0, "{}", told(&o));
    }

    #[test]
    fn variable_refresh_learns_nothing_from_a_flip_it_waited_for() {
        let o = run(Sim {
            interval: HZ120,
            vblank: VBLANK_4K120,
            variable: true,
            took: |i, r| igpu(i, r, 5 * MS),
            tail: |r| MS * 3 / 10 + MS.mul_f64(1.7 * r),
            client: |_| MS / 10,
            frames: FRAMES,
        });
        assert!(o.tails.iter().all(|&t| t <= TAIL_START), "{}", told(&o));
        assert!(o.longest_wait < 3 * MS, "the monitor waits, it does not skip: {}", told(&o));
    }
}
