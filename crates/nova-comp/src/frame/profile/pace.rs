// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pace of a monitor's frames in the statistics
//! ([`crate::frame::clock::pace`]): what came on screen and how late, how
//! long client commits took to it, how each frame was planned and why, what
//! its budget is made of, how well the vblanks were foreseen, how much
//! slack frames had before the vblank interval, and which surfaces hear
//! their callbacks after the draw (too slow for the vblank).

use super::Timing;
use crate::{
    frame::clock::{margin::Margin, pace::Landing, predict::Spread},
    render::cursor_plane::Off as CursorOff,
};
use std::{fmt, time::{Duration, Instant}};

/// The cursor worker's ioctls of a period: how many, their time and the
/// longest, and how many waited ([`CursorKept`]'s neighbour: why fast or not).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CursorMoves {
    pub count: u64,
    pub total: Duration,
    pub max: Duration,
    /// Slow ones asked while a frame was queued, while none was, and of
    /// all those, on variable refresh.
    pub slow_queued: u64,
    pub slow_free: u64,
    pub slow_variable: u64,
}

/// Why a cursor that moved stayed in the frames, not moved outside them
/// (`backend/udev/cursor_move.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorKept {
    /// A flip was queued: its commit would put the plane back.
    Queued,
    /// Its look changed too: that is the plane's buffer.
    Look,
    /// The last frame drew it into the picture.
    Picture,
    /// The agent's halo is drawn under it.
    Halo,
    /// The monitor is turned.
    Turned,
    /// It would go over a window on an overlay plane, where the display may
    /// not show it: a frame takes the window off first.
    Plane,
}

impl CursorKept {
    pub const ALL: [CursorKept; 6] = [CursorKept::Queued, CursorKept::Look, CursorKept::Picture, CursorKept::Halo, CursorKept::Turned, CursorKept::Plane];

    pub fn name(self) -> &'static str {
        match self {
            CursorKept::Queued => "queued",
            CursorKept::Look => "look",
            CursorKept::Picture => "picture",
            CursorKept::Halo => "halo",
            CursorKept::Turned => "turned",
            CursorKept::Plane => "plane",
        }
    }
}

/// How a queued frame was planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Planned {
    /// Drawn late, against its budget.
    Late,
    /// The budget is about a period or more: capped to leave clients
    /// their window after the vblank ([`crate::frame::clock::pace::CLIENT_WINDOW`]),
    /// or at once past it.
    Capped,
    /// At once: nothing measured yet, or no vblank seen.
    Unmeasured,
    /// At once with variable refresh: after a pause, or too late for a
    /// period after the last flip.
    Variable,
    /// At once: a pointer motion that came alone moves the cursor plane now
    /// ([`crate::frame::clock::pace::alone`]).
    Pointer,
}

/// Callbacks of a moment on a monitor (`NovaState::send_frames_at`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Heard {
    /// Surfaces that heard right after a draw: too slow for the vblank.
    pub after_draw: u32,
    /// Surfaces found slow now, and found fast again.
    pub turned_slow: u32,
    pub turned_fast: u32,
    /// Windows that waited for a callback and heard none, covered by
    /// other windows ([`crate::frame::occlusion`]).
    pub held: u32,
    /// Windows a render found covered by other windows, per render.
    pub covered: u32,
    /// Windows a render skipped whose place the windows above them do not
    /// fill (under the shell's glass, or what the geometry missed).
    pub unfilled: u32,
}

impl std::ops::AddAssign for Heard {
    fn add_assign(&mut self, o: Self) {
        self.after_draw += o.after_draw;
        self.turned_slow += o.turned_slow;
        self.turned_fast += o.turned_fast;
        self.held += o.held;
        self.covered += o.covered;
        self.unfilled += o.unfilled;
    }
}

/// The pace counters of one period.
#[derive(Debug, Default)]
pub struct PaceStats {
    /// Frames that came on screen, and of them those a vblank or more late.
    shown: u32,
    late: u32,
    /// From a frame's first client commit to the vblank that showed it.
    commit_to_screen: Timing,
    /// The budget late frames were drawn against.
    budget: Timing,
    /// How much later than planned the draw of a frame began (the wake's lateness).
    slop: Timing,
    /// Frames whose pointer went to the cursor plane, not into the picture.
    cursor_plane: u32,
    /// Pointer motions shown by moving the cursor plane outside a frame
    /// (`backend/udev/cursor_move.rs`), what the worker's ioctls took and
    /// under what the slow ones were (`backend/udev/cursor_thread.rs`), and
    /// the motions kept in frames by [`CursorKept`].
    cursor_aside: u32,
    cursor_moves: CursorMoves,
    cursor_kept: [u32; CursorKept::ALL.len()],
    /// Frames with a pointer drawn into the picture, by why it stayed off
    /// the plane ([`CursorOff`], in the order of [`CursorOff::ALL`]).
    cursor_off: [u32; CursorOff::ALL.len()],
    /// The primary monitor's frames from the start of their draw to queued.
    draw_cpu: Timing,
    /// What its GPU took after a frame was queued, up to the fence.
    gpu_tail: Timing,
    /// What its predictor expects as the last frame left it, and its margin.
    journals: Option<(Spread, Margin)>,
    /// Late frames' slack before their vblank interval ([`Landing::slack_ms`]).
    slack: Slack,
    /// How its queued frames were planned: late, and at once by reason.
    planned: [u32; 5],
    /// Its queued frames with a fixed refresh and with variable refresh
    /// ([`crate::outputs::vrr`]).
    vrr: [u32; 2],
    /// Late frames' vblank stamp less the planned one, in ms.
    off: Option<(f64, f64, f64, u32)>,
    /// Between two vblanks of its frames shown one after the other.
    gap: Timing,
    gap_min: Option<Duration>,
    heard: Heard,
    /// How much later than the vblank they were drawn for late frames came
    /// on screen, in ms: the hitch time of Apple's hitch time ratio.
    hitch_late_ms: f64,
}

impl PaceStats {
    /// A queued frame came on screen at `shown`, landing so against its
    /// plan if it was drawn late; `commit`: its first client commit.
    pub fn presented(&mut self, shown: Instant, landing: Option<Landing>, commit: Option<Instant>) {
        self.shown += 1;
        if let Some(landing) = landing {
            if landing.late > 0 {
                self.late += 1;
                self.hitch_late_ms += landing.off_ms.max(0.0);
            }
            let (sum, min, max, n) = self.off.unwrap_or((0.0, f64::MAX, f64::MIN, 0));
            self.off = Some((sum + landing.off_ms, min.min(landing.off_ms), max.max(landing.off_ms), n + 1));
            self.slack.add(landing.slack_ms);
        }
        if let Some(commit) = commit {
            self.commit_to_screen.add(shown.saturating_duration_since(commit));
        }
    }

    /// Two frames of the primary monitor came on screen `gap` apart.
    pub fn vblank_gap(&mut self, gap: Duration) {
        self.gap.add(gap);
        self.gap_min = Some(self.gap_min.map_or(gap, |m| m.min(gap)));
    }

    /// A frame was queued, drawn against `budget` (late frames only), its
    /// draw beginning `slop` after its planned time, with the pointer on
    /// the cursor plane or not.
    /// The cursor plane was moved outside a frame.
    pub fn cursor_aside(&mut self) {
        self.cursor_aside += 1;
    }

    /// The cursor worker's ioctls since the last pass.
    pub fn cursor_moves(&mut self, m: CursorMoves) {
        let c = &mut self.cursor_moves;
        c.count += m.count;
        c.total += m.total;
        c.max = c.max.max(m.max);
        c.slow_queued += m.slow_queued;
        c.slow_free += m.slow_free;
        c.slow_variable += m.slow_variable;
    }

    /// A cursor that only moved was drawn in a
    /// frame all the same, for `why`.
    pub fn cursor_kept(&mut self, why: CursorKept) {
        self.cursor_kept[why as usize] += 1;
    }

    pub fn paced(&mut self, planned: Planned, budget: Option<Duration>, slop: Duration, cursor_plane: bool) {
        self.planned[planned as usize] += 1;
        if let Some(budget) = budget {
            self.budget.add(budget);
        }
        self.slop.add(slop);
        if cursor_plane {
            self.cursor_plane += 1;
        }
    }

    /// A frame of the primary monitor was queued `cpu` after its draw
    /// began; what its predictor expects and its margin are now these. What its budget is made of: the wake's lateness
    /// ([`Self::paced`]), this, the GPU's tail ([`Self::gpu_tail`]) and the margin.
    pub fn drawn(&mut self, cpu: Duration, journals: Spread, margin: Margin) {
        self.draw_cpu.add(cpu);
        self.journals = Some((journals, margin));
    }

    /// A frame of the primary monitor was queued with variable refresh
    /// (`on`) or a fixed one.
    pub fn vrr(&mut self, on: bool) {
        self.vrr[usize::from(on)] += 1;
    }

    /// The GPU finished a queued frame of the primary monitor `tail` after
    /// it was queued.
    pub fn gpu_tail(&mut self, tail: Duration) {
        self.gpu_tail.add(tail);
    }

    /// A frame drew its pointer into the picture, for `why`.
    pub fn cursor_off(&mut self, why: CursorOff) {
        self.cursor_off[why as usize] += 1;
    }

    /// Callbacks went out at a moment of a monitor.
    pub fn heard(&mut self, heard: Heard) {
        self.heard += heard;
    }

    /// The period's numbers, counting anew.
    pub fn take(&mut self) -> PaceReport {
        let report = PaceReport {
            shown: self.shown,
            late: self.late,
            commit_to_screen: self.commit_to_screen.count,
            commit_to_screen_avg_ms: self.commit_to_screen.avg_ms(),
            commit_to_screen_max_ms: self.commit_to_screen.max_ms(),
            budget_avg_ms: self.budget.avg_ms(),
            slop_avg_ms: self.slop.avg_ms(),
            slop_max_ms: self.slop.max_ms(),
            cursor_plane: self.cursor_plane,
            cursor_aside: self.cursor_aside,
            cursor_moves: self.cursor_moves,
            cursor_kept: self.cursor_kept,
            cursor_off: self.cursor_off,
            draw_cpu_avg_ms: self.draw_cpu.avg_ms(),
            draw_cpu_max_ms: self.draw_cpu.max_ms(),
            gpu_tail: self.gpu_tail.count,
            gpu_tail_avg_ms: self.gpu_tail.avg_ms(),
            gpu_tail_max_ms: self.gpu_tail.max_ms(),
            journals: self.journals,
            planned: self.planned,
            vrr: self.vrr,
            off_ms: self.off.map(|(sum, min, max, n)| (sum / n as f64, min, max)),
            slack: self.slack.report(),
            gap_avg_ms: self.gap.avg_ms(),
            gap_min_ms: self.gap_min.map_or(0.0, |d| d.as_secs_f64() * 1000.0),
            gap_max_ms: self.gap.max_ms(),
            heard: self.heard,
            hitch: Hitch { late_ms: self.hitch_late_ms },
        };
        *self = Self::default();
        report
    }
}

/// The pace part of a logged period.
#[derive(Debug, Clone, PartialEq)]
pub struct PaceReport {
    /// Frames on screen, and of them those that missed their vblank.
    pub shown: u32,
    pub late: u32,
    /// Frames with a client commit, and how long the first one took to the screen.
    pub commit_to_screen: u32,
    pub commit_to_screen_avg_ms: f64,
    pub commit_to_screen_max_ms: f64,
    pub budget_avg_ms: f64,
    pub slop_avg_ms: f64,
    pub slop_max_ms: f64,
    pub cursor_plane: u32,
    pub cursor_aside: u32,
    pub cursor_moves: CursorMoves,
    pub cursor_kept: [u32; CursorKept::ALL.len()],
    /// Frames with the pointer in the picture, by [`CursorOff`].
    pub cursor_off: [u32; CursorOff::ALL.len()],
    /// The primary monitor's draws: start to queued (CPU), and of those the
    /// GPU had not finished by then, queued to the fence.
    pub draw_cpu_avg_ms: f64,
    pub draw_cpu_max_ms: f64,
    pub gpu_tail: u32,
    pub gpu_tail_avg_ms: f64,
    pub gpu_tail_max_ms: f64,
    /// What its predictor expects at the end of the period, and its margin.
    pub journals: Option<(Spread, Margin)>,
    /// Late frames' slack before their vblank interval.
    pub slack: SlackReport,
    /// Queued frames by [`Planned`], in its order.
    pub planned: [u32; 5],
    /// Queued frames with a fixed refresh, and with variable refresh.
    pub vrr: [u32; 2],
    /// Late frames' stamp less the planned vblank: avg, min, max ms.
    pub off_ms: Option<(f64, f64, f64)>,
    /// Between consecutive vblanks of the primary monitor's frames.
    pub gap_avg_ms: f64,
    pub gap_min_ms: f64,
    pub gap_max_ms: f64,
    pub heard: Heard,
    /// Hitch time of the period ([`Hitch`]).
    pub hitch: Hitch,
}

/// Hitch time of a period, as Apple counts it ("Explore UI animation
/// hitches and the render loop", tech talk 10855): how much later than
/// expected frames came on screen. A frame is expected at the vblank it
/// was drawn for. Divided by the
/// period's length it is the hitch time ratio: under 5 ms/s mostly
/// unnoticeable, 5–10 worth a look, over 10 critical.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hitch {
    /// Late frames: their vblank stamp less the one planned.
    pub late_ms: f64,
}

impl fmt::Display for PaceReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "shown {} (late {}), commit to screen {} avg {:.2} max {:.2} ms, budget avg {:.2} ms, wake slop avg {:.2} max {:.2} ms, cursor plane {}",
            self.shown,
            self.late,
            self.commit_to_screen,
            self.commit_to_screen_avg_ms,
            self.commit_to_screen_max_ms,
            self.budget_avg_ms,
            self.slop_avg_ms,
            self.slop_max_ms,
            self.cursor_plane,
        )?;
        if self.cursor_aside > 0 || self.cursor_kept.iter().any(|&n| n > 0) {
            write!(f, " (moved outside frames {}", self.cursor_aside)?;
            let m = &self.cursor_moves;
            if m.count > 0 {
                let ms = |d: Duration| d.as_secs_f64() * 1000.0;
                write!(f, ", ioctl {} avg {:.3} max {:.3} ms", m.count, ms(m.total) / m.count as f64, ms(m.max))?;
                if m.slow_queued + m.slow_free > 0 {
                    write!(f, " slow: queued {} free {} vrr {}", m.slow_queued, m.slow_free, m.slow_variable)?;
                }
            }
            if self.cursor_kept.iter().any(|&n| n > 0) {
                write!(f, ", kept in frames:")?;
                for (why, n) in CursorKept::ALL.iter().zip(self.cursor_kept).filter(|(_, n)| *n > 0) {
                    write!(f, " {} {n}", why.name())?;
                }
            }
            write!(f, ")")?;
        }
        if self.cursor_off.iter().any(|&n| n > 0) {
            write!(f, " (off:")?;
            for (why, n) in CursorOff::ALL.iter().zip(self.cursor_off).filter(|(_, n)| *n > 0) {
                write!(f, " {} {n}", why.name())?;
            }
            write!(f, ")")?;
        }
        let [late, capped, unmeasured, variable, pointer] = self.planned;
        if late + capped + unmeasured + variable + pointer > 0 {
            write!(f, ", planned late {late} capped {capped} at once {} (unmeasured {unmeasured}, variable {variable}, pointer {pointer})", unmeasured + variable + pointer)?;
        }
        if let Some((avg, min, max)) = self.off_ms {
            write!(f, ", vblank vs plan avg {avg:+.2} min {min:+.2} max {max:+.2} ms")?;
        }
        let sl = self.slack;
        if sl.count > 0 {
            write!(f, ", slack {} min {:+.2} p50 {:+.2} ms", sl.count, sl.min_ms, sl.p50_ms)?;
        }
        if sl.unseen > 0 {
            write!(f, ", slack unseen {}", sl.unseen)?;
        }
        if self.gap_avg_ms > 0.0 {
            write!(f, ", vblank gap avg {:.2} min {:.2} max {:.2} ms", self.gap_avg_ms, self.gap_min_ms, self.gap_max_ms)?;
        }
        let h = self.heard;
        if h != Heard::default() {
            write!(f, ", callbacks after draw {} (turned slow {}, fast {})", h.after_draw, h.turned_slow, h.turned_fast)?;
        }
        if h.held + h.covered + h.unfilled > 0 {
            write!(f, ", covered windows {} held {} (skipped, not under windows {})", h.covered, h.held, h.unfilled)?;
        }
        let [fixed, variable] = self.vrr;
        if fixed + variable > 0 {
            write!(f, ", vrr {} (on {variable} of {} frames)", if variable > 0 && fixed == 0 { "on" } else if variable == 0 { "off" } else { "switched" }, fixed + variable)?;
        }
        if let Some((predict, margin)) = &self.journals {
            write!(
                f,
                ", draw cpu avg {:.2} max {:.2} ms, gpu after queue {} avg {:.2} max {:.2} ms, {predict}, {margin}",
                self.draw_cpu_avg_ms, self.draw_cpu_max_ms, self.gpu_tail, self.gpu_tail_avg_ms, self.gpu_tail_max_ms,
            )?;
        }
        Ok(())
    }
}

/// Bins of the slack histogram: [`SLACK_BIN_MS`] wide from
/// [`SLACK_LOW_MS`], a period of 120 Hz and more on either side of zero;
/// what falls outside counts in the end bins. Bounded: no sample is kept.
const SLACK_BINS: usize = 400;
const SLACK_BIN_MS: f64 = 0.05;
const SLACK_LOW_MS: f64 = -8.0;

/// The distribution of late frames' slack in a period: its least exactly,
/// its median to a bin.
#[derive(Debug)]
struct Slack {
    bins: [u32; SLACK_BINS],
    count: u32,
    min_ms: f64,
    /// Late frames whose ready time was not known by their vblank.
    unseen: u32,
}

impl Default for Slack {
    fn default() -> Self {
        Self { bins: [0; SLACK_BINS], count: 0, min_ms: f64::MAX, unseen: 0 }
    }
}

impl Slack {
    fn add(&mut self, slack_ms: Option<f64>) {
        let Some(ms) = slack_ms else {
            self.unseen += 1;
            return;
        };
        let bin = ((ms - SLACK_LOW_MS) / SLACK_BIN_MS).floor().clamp(0.0, (SLACK_BINS - 1) as f64) as usize;
        self.bins[bin] += 1;
        self.count += 1;
        self.min_ms = self.min_ms.min(ms);
    }

    fn report(&self) -> SlackReport {
        let mut seen = 0;
        let p50_bin = self.bins.iter().position(|&n| {
            seen += n;
            seen * 2 >= self.count
        });
        SlackReport {
            count: self.count,
            min_ms: if self.count > 0 { self.min_ms } else { 0.0 },
            // The middle of the median's bin.
            p50_ms: p50_bin.filter(|_| self.count > 0).map_or(0.0, |b| SLACK_LOW_MS + (b as f64 + 0.5) * SLACK_BIN_MS),
            unseen: self.unseen,
        }
    }
}

/// Late frames' slack before their vblank interval in a logged period:
/// how many had it known, its least and median in ms, and how many not.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SlackReport {
    pub count: u32,
    pub min_ms: f64,
    pub p50_ms: f64,
    pub unseen: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn landed(late: u32, off_ms: f64) -> Option<Landing> {
        Some(Landing { late, off_ms, slack_ms: None })
    }

    #[test]
    fn the_pace_of_frames_is_counted() {
        let first = Instant::now();
        let mut s = PaceStats::default();
        s.presented(first + 9 * MS, landed(0, 0.1), Some(first));
        s.presented(first + 17 * MS, landed(1, 8.3), Some(first + 2 * MS));
        s.presented(first + 30 * MS, None, None);
        s.paced(Planned::Late, Some(2 * MS), 6 * MS, true);
        s.paced(Planned::Capped, None, Duration::ZERO, false);
        let r = s.take();
        assert_eq!((r.shown, r.late, r.commit_to_screen, r.cursor_plane), (3, 1, 2, 1));
        assert_eq!(r.hitch, Hitch { late_ms: 8.3 }, "only the late frame's time past its vblank");
        assert!((r.commit_to_screen_avg_ms - 12.0).abs() < 1e-6 && (r.commit_to_screen_max_ms - 15.0).abs() < 1e-6, "{r:?}");
        assert!((r.budget_avg_ms - 2.0).abs() < 1e-6 && (r.slop_avg_ms - 3.0).abs() < 1e-6, "{r:?}");
        let line = r.to_string();
        assert!(line.starts_with("shown 3 (late 1), commit to screen 2 avg 12.00 max 15.00 ms"), "{line}");
        assert!(line.contains("planned late 1 capped 1 at once 0 (unmeasured 0, variable 0, pointer 0)"), "{line}");
        assert!(line.contains("vblank vs plan avg +4.20 min +0.10 max +8.30 ms"), "{line}");
        assert!(!line.contains("frame edge") && !line.contains("callbacks"), "nothing of what was not seen: {line}");
        assert_eq!(s.take().shown, 0, "counted anew");
    }

    #[test]
    fn the_line_says_whether_the_refresh_varied() {
        let mut s = PaceStats::default();
        assert!(!s.take().to_string().contains("vrr"), "no frames: nothing said");
        s.vrr(false);
        s.vrr(false);
        assert!(s.take().to_string().contains("vrr off (on 0 of 2 frames)"));
        s.vrr(false);
        s.vrr(true);
        assert!(s.take().to_string().contains("vrr switched (on 1 of 2 frames)"));
    }

    #[test]
    fn the_budget_is_told_with_its_parts() {
        let mut s = PaceStats::default();
        let expected = Spread { edge: Some(3 * MS) };
        s.drawn(MS, Spread::default(), Margin::default());
        s.drawn(3 * MS, expected, Margin::new(MS / 3));
        s.gpu_tail(2 * MS);
        s.vblank_gap(8 * MS);
        s.vblank_gap(9 * MS);
        s.heard(Heard { after_draw: 2, turned_slow: 1, turned_fast: 0, ..Default::default() });
        s.heard(Heard { after_draw: 1, turned_slow: 0, turned_fast: 1, ..Default::default() });
        let line = s.take().to_string();
        assert!(line.contains("vblank gap avg 8.50 min 8.00 max 9.00 ms"), "{line}");
        assert!(line.contains("callbacks after draw 3 (turned slow 1, fast 1)"), "{line}");
        assert!(
            line.contains("draw cpu avg 2.00 max 3.00 ms, gpu after queue 1 avg 2.00 max 2.00 ms, frame edge 3.00 ms, margin 0.83 (vblank 0.33 tail 0.50) ms"),
            "{line}"
        );
    }

    #[test]
    fn the_slack_is_told_by_its_least_and_median() {
        let t0 = Instant::now();
        let mut s = PaceStats::default();
        for slack in [0.42, 1.0, 1.3, 2.1, -0.3] {
            s.presented(t0, Some(Landing { late: 0, off_ms: 0.0, slack_ms: Some(slack) }), None);
        }
        s.presented(t0, landed(1, 8.3), None);
        s.presented(t0, Some(Landing { late: 0, off_ms: 0.0, slack_ms: Some(99.0) }), None);
        let r = s.take();
        assert_eq!((r.slack.count, r.slack.unseen), (6, 1));
        assert!((r.slack.min_ms + 0.3).abs() < 1e-9, "{:?}", r.slack);
        assert!((r.slack.p50_ms - 1.025).abs() < 1e-9, "the middle of the (lower) median's bin: {:?}", r.slack);
        let line = r.to_string();
        assert!(line.contains(", slack 6 min -0.30 p50 +1.03 ms, slack unseen 1"), "{line}");
        assert_eq!(s.take().slack, SlackReport::default(), "counted anew");
    }
}
