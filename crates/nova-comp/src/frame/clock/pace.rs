// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Late drawing: a monitor's frame is drawn as late as it can be and still
//! be on the vblank that shows it, so a client's buffer committed right
//! after its frame callback reaches the screen one refresh later, not two
//! (`docs/FRAME-PACING.md`).
//!
//! The time a frame takes — from the wake that draws it to the GPU being
//! done with it — is the upper edge of what the monitor's recent frames
//! took ([`super::predict`]). What it takes after that until the kernel takes
//! the commit before the vblank interval is the monitor's margin
//! ([`Margin`]): the interval from the mode's timings and the kernel's tail,
//! learned from the frames that missed their vblank though ready in time.
//! A miss widens one of the two, by its cause: a frame beyond its
//! prediction holds the predictor's edge ([`Predictor::missed`]), one
//! within it raises the kernel's tail; a frame the plan gave less than its
//! budget teaches nothing. A frame leaves clients [`CLIENT_WINDOW`] after
//! the vblank; one whose budget is a period or more is capped to that
//! ([`plan`]). Pure logic: the backend measures and arms the timer, the tests
//! drive it with synthetic vblanks.
//!
//! Frame callbacks go out when a frame is on screen (its vblank), not when
//! it is drawn: a client then has the period less the budget to commit,
//! and its buffer is in the late draw of the same period.

use super::{margin::Margin, predict::Predictor};
use std::time::{Duration, Instant};

/// How long after its vblank a late draw starts at the earliest: what a
/// client that redraws on its callback has to commit and still be in the
/// next frame. The frame probe and quick clients commit within 0.1–0.5 ms;
/// slower ones hear after the draw anyway ([`super::heed`]). Each
/// millisecond of it is taken from frames whose budget is a whole period:
/// those over `period − window` miss their vblank (shown a period later,
/// as they would be drawn at once), the rest make it.
pub const CLIENT_WINDOW: Duration = Duration::from_millis(1);


/// When to draw a frame and which vblank it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// Draw it at this time, not before.
    pub render_at: Instant,
    /// The vblank it is meant for; `None` where nothing is known of the
    /// monitor's vblanks yet.
    pub shown_at: Option<Instant>,
    /// Drawn late, against a measured budget (not at once).
    pub late: bool,
}

/// How long the phase of the last vblank seen is good for. Nothing flips
/// while nothing changes, and the mode's nominal period is off the
/// monitor's real one by tens of ppm: 100 ppm is half a millisecond in
/// five seconds, and a whole period at 120 Hz in under a minute and a half.
pub const PHASE_KEPT: Duration = Duration::from_secs(5);

/// The plan for the next frame at `now`: the frame is drawn `budget`
/// before the first vblank it can still make; with nothing measured it
/// is drawn at once. `queued`: a frame waits for the next vblank already,
/// so this one is for the one after.
///
/// A budget of a period or more, less [`CLIENT_WINDOW`], is capped to
/// that: the frame starts that window after the vblank and is meant for
/// the next one, which it makes unless it really takes the whole period
/// (then it is a period late, as drawn at once). Drawing at once instead
/// would be ready no sooner and would take every client's commit made on
/// its callback two periods to the screen. Past that start, a capped frame
/// is drawn at once for the same vblank: it may still make it.
///
/// `variable`: the monitor runs variable refresh. It shows a flip as soon
/// as it is ready, but never sooner than a period after the last one (its
/// fastest rate), so frames that follow each other closely still come a
/// period apart, and are drawn late like on a fixed rate (KWin's
/// `RenderLoop`: target = last presentation + period). A frame after a
/// pause, or one too late for that vblank, is drawn at once: the monitor
/// waits for it, not the other way round.
///
/// After a rest longer than [`PHASE_KEPT`] the vblanks counted on from the
/// last one are a guess (#995): the frame is drawn at once and aims at
/// nothing — drawn late, it waited for a vblank that is not there, or
/// counted as a miss the margin then grew by. Its flip brings the phase.
pub fn plan(last_vblank: Option<Instant>, interval: Duration, budget: Option<Duration>, queued: bool, variable: bool, now: Instant) -> Plan {
    let Some(last) = last_vblank else { return Plan { render_at: now, shown_at: None, late: false } };
    let cap = interval.saturating_sub(CLIENT_WINDOW);
    let capped = capped(budget, interval);
    let budget = budget.map(|b| b.min(cap)).filter(|b| !b.is_zero());
    if variable && !queued && now >= last + interval {
        return Plan { render_at: now, shown_at: Some(now + budget.unwrap_or_default()), late: false };
    }
    let first = next_vblank(last, interval, now) + if queued { interval } else { Duration::ZERO };
    if !queued && now.saturating_duration_since(last) > PHASE_KEPT {
        return Plan { render_at: now, shown_at: Some(first), late: false };
    }
    match budget {
        None => Plan { render_at: now, shown_at: Some(first), late: false },
        Some(budget) if first - budget >= now => Plan { render_at: first - budget, shown_at: Some(first), late: true },
        Some(budget) if variable => Plan { render_at: now, shown_at: Some(first.max(now + budget)), late: false },
        Some(_) if capped => Plan { render_at: now, shown_at: Some(first), late: false },
        // At most one step: the budget is shorter than a period.
        Some(budget) => Plan { render_at: first + interval - budget, shown_at: Some(first + interval), late: true },
    }
}

/// The budget is capped by [`plan`]: frames take about a period.
pub fn capped(budget: Option<Duration>, interval: Duration) -> bool {
    budget.is_some_and(|b| b >= interval.saturating_sub(CLIENT_WINDOW))
}

/// What share of a period a pointer motion must come after the one before
/// to count as alone ([`alone`]): two motions a period or more (mice of
/// 1000 Hz, trackpads of 125+ Hz) are a stream, fewer are single steps.
const ALONE_SHARE: u32 = 2;

/// A pointer motion that came `gap` after the one before (`None`: the first
/// after a rest), at `at`, after the monitor's last flip `flipped` — not
/// while a frame waited for its vblank — came alone: its frame moves the
/// cursor at once ([`Pace::at_once`]), shown on the next vblank — P/2 after
/// it on average. One that waited for a queued flip is drawn late with the
/// ones that come meanwhile: drawn at once after that vblank, each step of
/// a 125 Hz hand would hold the next behind its flip, a period more each.
/// A stream (a 1000 Hz mouse) is drawn late instead: one commit per period
/// either way (atomic KMS), and late it carries the newest position, a
/// budget old rather than a period old — at once it would carry the first
/// motion after the vblank and the cursor would trail the hand by a period.
/// Mutter moves the cursor at once with the legacy cursor ioctl, which
/// atomic NovaOS does not mix in (one owner of the planes' state).
pub fn alone(gap: Option<Duration>, at: Instant, flipped: Option<Instant>, interval: Duration) -> bool {
    !gap.is_some_and(|g| g < interval / ALONE_SHARE) && !flipped.is_some_and(|f| at < f)
}

/// When fast surfaces hear their early callback after a vblank at `shown`
/// ([`super::heed::Moment::Early`]): `lead` before the late draw of the next
/// frame ([`plan`] with the render `budget`), at `now` at the soonest;
/// `None` when that frame is not drawn late (nothing measured, capped):
/// they hear now, as on the vblank.
pub fn early_at(shown: Instant, interval: Duration, budget: Option<Duration>, variable: bool, lead: Duration, now: Instant) -> Option<Instant> {
    let p = plan(Some(shown), interval, budget, false, variable, now);
    p.late.then(|| p.render_at.checked_sub(lead).map_or(now, |at| at.max(now)))
}

/// The first vblank after `now`, from one seen at `last`.
pub fn next_vblank(last: Instant, interval: Duration, now: Instant) -> Instant {
    if last > now {
        return last;
    }
    let periods = (now.duration_since(last).as_nanos() / interval.as_nanos().max(1) + 1).min(u32::MAX as u128) as u32;
    last + interval * periods
}

/// How many vblanks after the one it was meant for a frame came on
/// screen at `shown`: 0 when on time. Half a period of slack absorbs the
/// jitter of the stamps.
pub fn late_by(aimed: Instant, shown: Instant, interval: Duration) -> u32 {
    let over = shown.saturating_duration_since(aimed) + interval / 2;
    (over.as_nanos() / interval.as_nanos().max(1)).min(u32::MAX as u128) as u32
}

/// The kernel's CLOCK_MONOTONIC `stamp` as an [`Instant`] (the same clock
/// on Linux), given both clocks read at the same moment.
pub fn instant_of(stamp: Duration, now: Instant, mono_now: Duration) -> Instant {
    now.checked_sub(mono_now.saturating_sub(stamp)).unwrap_or(now)
}

/// How old a flip's stamp may be and still be the flip's: the event is
/// read within a period or two; a second is a loop that stood still.
const STAMP_AGE: Duration = Duration::from_secs(1);

/// The kernel's stamp of a flip, if it can be one: not zero (drivers that
/// do not stamp their events send 0), not ahead of the clock, not older
/// than [`STAMP_AGE`]. Otherwise the time the event was read stands in —
/// a stamp of 0 put every vblank at the machine's start, and clients were
/// told their frames were shown then.
pub fn trusted_stamp(stamp: Duration, mono_now: Duration) -> Option<Duration> {
    (!stamp.is_zero() && stamp <= mono_now && mono_now - stamp <= STAMP_AGE).then_some(stamp)
}

/// CLOCK_MONOTONIC now.
pub fn monotonic_now() -> Duration {
    use smithay::reexports::rustix::time::{clock_gettime, ClockId};
    let t = clock_gettime(ClockId::Monotonic);
    Duration::new(t.tv_sec.max(0) as u64, t.tv_nsec.clamp(0, 999_999_999) as u32)
}

/// How a frame drawn late landed ([`Pace::presented`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    /// Vblanks after the one it was drawn for: 0 on time.
    pub late: u32,
    /// Its vblank stamp less the one planned, in ms: how well the vblanks
    /// are foreseen (with variable refresh above all).
    pub off_ms: f64,
    /// How long before the planned vblank interval started it was ready,
    /// in ms ([`Margin::slack_ms`]): negative, after. `None`: its ready
    /// time is unknown (its fence not heard by the vblank).
    pub slack_ms: Option<f64>,
}

/// Why a frame is drawn, the heaviest change in it named: a label for the
/// profile, never a price of its own — kinds of frames cost too
/// differently within a kind (the Dock's scene 1 ms, a focus change's 9)
/// for a journal of each to plan them (`docs/FRAME-ARCHITECTURE-RESEARCH.md` §3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Work {
    /// Only windows drew new buffers: their content made anew in the kept
    /// scene ([`crate::render::Kept`]).
    #[default]
    Render,
    /// Only the pointer moved.
    Pointer,
    /// Only the wallpaper changed (and maybe the pointer).
    Ambient,
    /// The shell's scene is built anew (and maybe windows drew too).
    Scene,
    /// The scene is built anew while windows move: come in, go, glide, or
    /// light up and dim with focus, or desktops slide with all their
    /// windows — whole windows redrawn every frame, several times a cheap
    /// scene's cost (the Dock, a panel).
    Motion,
}

impl Work {
    /// The work of a frame that builds the scene anew: [`Work::Motion`]
    /// while windows move (`windows`) or desktops slide (`desks`), else
    /// [`Work::Scene`]. A desktop sliding is whole windows going across
    /// the screen, not a cheap scene's change.
    pub fn of_scene(windows: bool, desks: bool) -> Work {
        if windows || desks {
            Work::Motion
        } else {
            Work::Scene
        }
    }
}

/// One monitor's late drawing: what its frames will cost, the margin
/// kept after that, and which vblank the queued one was meant for.
#[derive(Debug, Clone, Default)]
pub struct Pace {
    /// Kept between a frame being ready and its vblank: the interval and
    /// the kernel's tail ([`Margin`]).
    pub margin: Margin,
    /// What its frames will cost ([`Predictor`]).
    pub predict: Predictor,
    /// The vblank the queued frame was drawn for, when it was drawn late.
    aimed: Option<Instant>,
    /// The frame held for its time ([`Self::plan`]).
    held: Option<Plan>,
    /// When the clients heard their callbacks on the last vblank ([`Self::called`]).
    called: Option<Instant>,
    /// The number of the queued frame and when it was ready ([`Self::ready`]).
    frame: u64,
    ready: Option<Instant>,
    /// The queued frame's start, the cost it was planned with, and whether
    /// the plan gave it less than its budget (the clients' window).
    started: Option<(Instant, Duration, bool)>,
    /// The queued frame has no fence: its time is its CPU's ([`Self::blind`]).
    blind: bool,
}

impl Pace {
    /// The pace of a monitor whose vblank interval lasts `vblank`
    /// ([`super::margin::vblank_of`]).
    pub fn new(vblank: Duration) -> Self {
        Self { margin: Margin::new(vblank), ..Self::default() }
    }

    /// How long before its vblank a frame starts: its predicted cost and
    /// the margin; `None` before anything was measured.
    pub fn budget(&self) -> Option<Duration> {
        self.predict.expect().map(|cost| cost + self.margin.get())
    }

    /// The plan of a due frame at `now`: the one held already, or a new
    /// one ([`plan`]; `variable`: the monitor runs variable refresh).
    ///
    /// A frame held by a budget that has grown since (a frame measured
    /// meanwhile took longer) keeps its vblank but starts by the larger
    /// budget, never later than it was to — at once, if that time has
    /// passed.
    pub fn plan(&mut self, last_vblank: Option<Instant>, interval: Duration, variable: bool, now: Instant) -> Plan {
        let budget = self.budget();
        if let Some(held) = self.held {
            let had = held.shown_at.map(|shown| shown.saturating_duration_since(held.render_at));
            let Some(budget) = budget.filter(|&b| had.is_some_and(|h| b > h)) else { return held };
            let budget = budget.min(interval.saturating_sub(CLIENT_WINDOW));
            let replanned = match held.shown_at {
                Some(shown) => Plan { render_at: (shown - budget).max(now).min(held.render_at), ..held },
                None => Plan { render_at: now, ..held },
            };
            self.held = (replanned.render_at > now).then_some(replanned);
            return replanned;
        }
        let mut plan = plan(last_vblank, interval, budget, false, variable, now);
        // The clients' window counts from when they heard, not from the
        // vblank's stamp: a loop that got to the vblank late (a busy
        // machine) still leaves it whole. The vblank stays the one aimed at.
        if let Some(floor) = self.called.map(|at| at + CLIENT_WINDOW).filter(|&f| plan.late && f > plan.render_at) {
            plan.render_at = floor;
        }
        if plan.render_at > now {
            self.held = Some(plan);
        }
        plan
    }

    /// The plan of a frame drawn now ([`alone`]): any frame held is
    /// dropped (its work is in this one), and it is for the first vblank
    /// after `now` — on variable refresh no sooner than a period after the
    /// last flip, at once after a pause.
    pub fn at_once(&mut self, last_vblank: Option<Instant>, interval: Duration, variable: bool, now: Instant) -> Plan {
        self.held = None;
        let shown_at = last_vblank.map(|last| match variable {
            true => now.max(last + interval),
            false => next_vblank(last, interval, now),
        });
        Plan { render_at: now, shown_at, late: false }
    }

    /// The frame held for later, if any.
    pub fn held(&self) -> Option<Plan> {
        self.held
    }

    /// The held frame was drawn (or given up: the monitor stopped).
    pub fn release(&mut self) {
        self.held = None;
    }

    /// The monitor's refresh changed (variable on or off,
    /// [`crate::outputs::vrr`]): the frame queued or held was planned for
    /// the other, and is judged by nothing — one shown at the old pace a
    /// period after its plan would teach the kernel's tail a miss that was
    /// none, and a real miss under the new one would go unseen. The
    /// predictor stays: a frame costs the same at either refresh.
    pub fn refresh_changed(&mut self) {
        self.held = None;
        self.aimed = None;
        self.started = None;
        self.ready = None;
        self.blind = false;
    }

    /// Its clients heard their callbacks at `at`, on a vblank: the next
    /// late draw starts no sooner than [`CLIENT_WINDOW`] after that.
    pub fn called(&mut self, at: Instant) {
        self.called = Some(at);
    }

    /// The frame drawn from `plan` was queued: its number, for
    /// [`Self::ready`] and [`Self::learn`].
    pub fn queued(&mut self, plan: Plan) -> u64 {
        self.held = None;
        self.called = None;
        self.aimed = plan.shown_at.filter(|_| plan.late);
        self.frame += 1;
        self.ready = None;
        self.blind = false;
        let cost = self.predict.expect().unwrap_or_default();
        let short = plan.shown_at.zip(self.budget()).is_some_and(|(shown, budget)| shown.saturating_duration_since(plan.render_at) < budget);
        self.started = Some((plan.render_at, cost, short));
        self.predict.queued(self.frame);
        self.frame
    }

    /// Queued frame number `frame` was ready at `at`: its GPU work done
    /// (the fence), and queued. A fence heard after its vblank is of a
    /// frame judged already, and changes nothing.
    pub fn ready(&mut self, frame: u64, at: Instant) {
        if frame == self.frame {
            self.ready = Some(at);
        }
    }

    /// Queued frame number `frame` has no fence to wait for: it took `took`
    /// on the CPU until queued at `at`, and what the GPU takes after that is
    /// unseen. The predictor learns the CPU's time; where it landed teaches
    /// the margin's blind part ([`Margin::blind_missed`]), not the kernel's tail.
    pub fn blind(&mut self, frame: u64, took: Duration, at: Instant) {
        if frame == self.frame {
            self.blind = true;
            self.ready = None;
        }
        self.learn(frame, took, at);
    }

    /// Frame number `frame` took `took`, done at `at` (its fence, or queued
    /// without one): the predictor learns. Whether it was the frame queued
    /// last ([`Predictor::learn`]).
    pub fn learn(&mut self, frame: u64, took: Duration, at: Instant) -> bool {
        self.predict.learn(frame, took, at)
    }

    /// A queued frame came on screen at `shown`: how it landed against
    /// the vblank it was drawn for (nothing when it was not drawn late).
    /// A miss widens one thing, by its cause:
    /// - the plan gave the frame less than its budget (the clients'
    ///   window): nothing — it was not expected to make it;
    /// - the frame took more than its predicted cost: the predictor's edge
    ///   holds ([`Predictor::missed`]);
    /// - it was within its cost, ready before the vblank interval (or its
    ///   ready time unseen): the kernel needed more than the tail
    ///   ([`Margin::missed`]).
    ///
    /// A frame on time lets the tail fall ([`Margin::on_time`]).
    ///
    /// `variable`: the monitor runs variable refresh. Its flips a period or
    /// more later than planned are its own pacing — no sooner than a period
    /// after the last flip, a frame repeated while it waited (low framerate
    /// compensation) — not the kernel's: a commit the kernel takes late is
    /// shown as soon as it is taken, a fraction of a period later. So such a
    /// flip teaches the tail nothing, and the predictor only when the frame
    /// was ready after its vblank's interval began. Live (2026-10-27, G8,
    /// VRR) the tail learnt from them sat at its cap (P/4) with frames ready
    /// 5 ms early at the median, and the budget of every frame — and the
    /// latency of every input a client answers — grew by it.
    pub fn presented(&mut self, shown: Instant, interval: Duration, variable: bool) -> Option<Landing> {
        let aimed = self.aimed.take()?;
        let late = late_by(aimed, shown, interval);
        let off = if shown >= aimed { (shown - aimed).as_secs_f64() } else { -(aimed - shown).as_secs_f64() };
        let ready = self.ready.take();
        let slack_ms = ready.map(|ready| self.margin.slack_ms(aimed, ready));
        let started = self.started.take();
        let short = started.is_some_and(|(_, _, short)| short);
        let over = ready.zip(started).is_some_and(|(ready, (from, cost, _))| ready.saturating_duration_since(from) > cost);
        let blind = std::mem::take(&mut self.blind);
        match () {
            _ if late == 0 => self.margin.on_time(shown),
            _ if short => {}
            // A blind frame's miss is the GPU's or the kernel's, unseen which
            // (#1628); with variable refresh, maybe the monitor's own pace.
            _ if blind && variable => {}
            _ if blind => {
                if let Some((from, cost, _)) = started {
                    self.margin.blind_missed(aimed.saturating_duration_since(from), cost, interval, shown);
                }
            }
            _ if slack_ms.is_some_and(|s| s <= 0.0) || (over && !variable) => self.predict.missed(shown),
            _ if variable => {}
            _ => self.margin.missed(slack_ms, interval, shown),
        }
        Some(Landing { late, off_ms: off * 1000.0, slack_ms })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::clock::predict::journal::Journal;

    #[test]
    fn a_flip_stamp_is_trusted_only_when_it_can_be_the_flips() {
        let now = Duration::from_secs(1000);
        assert_eq!(trusted_stamp(now - Duration::from_millis(3), now), Some(now - Duration::from_millis(3)));
        assert_eq!(trusted_stamp(Duration::ZERO, now), None, "a driver that does not stamp");
        assert_eq!(trusted_stamp(now + Duration::from_millis(1), now), None, "ahead of the clock");
        assert_eq!(trusted_stamp(now - Duration::from_secs(5), now), None, "of some other time");
    }

    const HZ120: Duration = Duration::from_nanos(8_333_333);
    const MS: Duration = Duration::from_millis(1);
    /// The margin of a monitor whose timings are unknown, before it learned anything.
    const MARGIN: Duration = Duration::from_millis(1);

    #[test]
    fn the_default_margin_is_what_the_tests_budget() {
        assert_eq!(Margin::default().get(), MARGIN);
    }

    fn steady_journal(journal: &mut Journal, t0: Instant, took: Duration, frames: u32) -> Instant {
        let mut at = t0;
        for _ in 0..frames {
            at += HZ120;
            journal.add(took, at);
        }
        at
    }

    /// Frames each taking `took`, a period apart from `t0`; the last instant.
    fn steady(pace: &mut Pace, t0: Instant, took: Duration, frames: u32) -> Instant {
        let mut at = t0;
        for _ in 0..frames {
            at += HZ120;
            pace.predict.teach(took, at);
        }
        at
    }

    #[test]
    fn nothing_measured_draws_at_once() {
        let t0 = Instant::now();
        let p = plan(Some(t0), HZ120, Journal::default().budget(MARGIN), false, false, t0 + MS);
        assert_eq!(p, Plan { render_at: t0 + MS, shown_at: Some(t0 + HZ120), late: false });
        let p = plan(None, HZ120, Some(2 * MS), false, false, t0);
        assert_eq!(p, Plan { render_at: t0, shown_at: None, late: false }, "no vblank seen yet");
    }

    #[test]
    fn steady_frames_draw_just_before_the_vblank() {
        let t0 = Instant::now();
        let mut j = Journal::default();
        let at = steady_journal(&mut j, t0, 2 * MS, 200);
        let budget = j.budget(MARGIN).unwrap();
        assert!(budget >= 2 * MS + MARGIN && budget < 2 * MS + MARGIN + MS / 10, "{budget:?}");
        // Right after a vblank: wait until the budget before the next one.
        let p = plan(Some(at), HZ120, Some(budget), false, false, at + MS / 5);
        assert_eq!(p.shown_at, Some(at + HZ120));
        assert_eq!(p.render_at, at + HZ120 - budget);
        assert!(p.late);
    }

    #[test]
    fn too_late_for_this_vblank_aims_at_the_next() {
        let t0 = Instant::now();
        let budget = 3 * MS;
        // 6 ms after a vblank at 120 Hz: 2.3 ms are left, less than the budget.
        let p = plan(Some(t0), HZ120, Some(budget), false, false, t0 + 6 * MS);
        assert_eq!(p.shown_at, Some(t0 + HZ120 * 2));
        assert_eq!(p.render_at, t0 + HZ120 * 2 - budget);
        // Exactly on time still makes it.
        let p = plan(Some(t0), HZ120, Some(budget), false, false, t0 + HZ120 - budget);
        assert_eq!(p.shown_at, Some(t0 + HZ120));
    }

    #[test]
    fn a_queued_frame_pushes_the_next_one_a_period_on() {
        let t0 = Instant::now();
        let p = plan(Some(t0), HZ120, Some(2 * MS), true, false, t0 + MS);
        assert_eq!(p.shown_at, Some(t0 + HZ120 * 2));
        let p = plan(Some(t0), HZ120, None, true, false, t0 + MS);
        assert_eq!(p, Plan { render_at: t0 + MS, shown_at: Some(t0 + HZ120 * 2), late: false });
    }

    #[test]
    fn a_missed_vblank_widens_the_tail_and_keeps_drawing_late() {
        let t0 = Instant::now();
        let mut pace = Pace::default();
        steady(&mut pace, t0, 2 * MS, 200);
        let last = t0 + HZ120 * 200;
        let p = pace.plan(Some(last), HZ120, false, last + MS / 10);
        assert!(p.late && pace.held() == Some(p), "held for its time");
        assert_eq!(pace.plan(Some(last), HZ120, false, p.render_at), p, "the held plan stands, whatever the time of the wake");
        pace.queued(p);
        assert!(pace.held().is_none());
        // It came a vblank late, within its edge, its ready time unseen:
        // the kernel's tail takes a step.
        let budget = pace.budget().unwrap();
        assert_eq!(pace.presented(p.shown_at.unwrap() + HZ120, HZ120, false).map(|l| l.late), Some(1));
        let wider = pace.budget().unwrap();
        assert_eq!(wider, budget + MS / 4, "a step wider, not a whole period");
        let next = pace.plan(Some(last + HZ120 * 2), HZ120, false, last + HZ120 * 2 + MS / 10);
        assert!(next.late && next.render_at == last + HZ120 * 3 - wider, "still drawn late: {next:?}");
        pace.queued(next);
        assert_eq!(pace.presented(last + HZ120 * 3, HZ120, false), Some(Landing { late: 0, off_ms: 0.0, slack_ms: None }));
        pace.queued(Plan { render_at: last, shown_at: Some(last), late: false });
        assert_eq!(pace.presented(last + HZ120 * 5, HZ120, false), None, "a frame drawn at once is not judged");
    }

    /// A monitor of variable refresh that shows late frames a period
    /// late though they were ready in time (its own pacing): neither the
    /// kernel's tail nor the journal's edge grows, and the budget — what
    /// every input a client answers waits for — stays as frames need. On a
    /// fixed rate the same landings are the kernel's and raise the tail.
    #[test]
    fn late_flips_of_variable_refresh_teach_nothing() {
        let run = |variable: bool| {
            let t0 = Instant::now();
            let mut pace = Pace::default();
            let mut last = steady(&mut pace, t0, MS, 200);
            let budget = pace.budget().unwrap();
            for i in 0..20 {
                let p = pace.plan(Some(last), HZ120, variable, last + MS);
                assert!(p.late, "{p:?}");
                let frame = pace.queued(p);
                // Ready well before its vblank: within its edge.
                pace.learn(frame, MS, p.render_at + MS);
                pace.ready(frame, p.render_at + MS);
                pace.release();
                // Every other one flips a period late.
                let shown = p.shown_at.unwrap() + if i % 2 == 0 { HZ120 } else { Duration::ZERO };
                pace.presented(shown, HZ120, variable);
                last = shown;
            }
            (pace.budget().unwrap(), budget)
        };
        let (after, before) = run(true);
        assert!(after <= before, "variable: {after:?} after {before:?}");
        let (after, before) = run(false);
        assert!(after > before + MS, "fixed rate: the kernel's tail rose, {after:?} after {before:?}");
    }

    #[test]
    fn a_budget_of_a_whole_period_leaves_clients_their_window() {
        let t0 = Instant::now();
        // Right after the vblank: wait for the clients' commits, then draw.
        let p = plan(Some(t0), HZ120, Some(HZ120 * 2), false, false, t0 + MS / 10);
        assert_eq!(p, Plan { render_at: t0 + CLIENT_WINDOW, shown_at: Some(t0 + HZ120), late: true });
        assert!(capped(Some(HZ120), HZ120) && !capped(Some(HZ120 - CLIENT_WINDOW * 2), HZ120));
        // A commit after the window: at once, for the same vblank.
        let p = plan(Some(t0), HZ120, Some(HZ120), false, false, t0 + 3 * MS);
        assert_eq!(p, Plan { render_at: t0 + 3 * MS, shown_at: Some(t0 + HZ120), late: false });
        // Not so with a budget that fits: that frame waits for the next vblank.
        let p = plan(Some(t0), HZ120, Some(6 * MS), false, false, t0 + 3 * MS);
        assert_eq!(p.shown_at, Some(t0 + HZ120 * 2));
    }

    /// #995: a frame after a long rest is drawn at once and judged by
    /// nothing; one right after a vblank is drawn late, as before.
    #[test]
    fn after_a_long_rest_the_phase_is_not_trusted() {
        let t0 = Instant::now();
        let mut pace = Pace::default();
        let last = steady(&mut pace, t0, MS, 200);
        let soon = last + PHASE_KEPT - MS;
        assert!(pace.plan(Some(last), HZ120, false, soon).late, "within the phase kept: drawn late");
        pace.release();
        // A minute later, 3 ms before where the vblank would be by the nominal period.
        let now = next_vblank(last, HZ120, last + Duration::from_secs(60)) - 3 * MS;
        let p = pace.plan(Some(last), HZ120, false, now);
        assert_eq!((p.render_at, p.late), (now, false), "drawn at once: {p:?}");
        assert!(pace.held().is_none() && p.shown_at.is_some(), "clients are still told a time");
        // Shown half a period off the guess: no miss is learned from it.
        let margin = pace.margin.get();
        pace.queued(p);
        assert!(pace.presented(p.shown_at.unwrap() + HZ120 * 3 / 4, HZ120, false).is_none(), "judged by nothing");
        assert_eq!(pace.margin.get(), margin);
    }

    #[test]
    fn work_of_a_scene_is_motion_while_desks_slide() {
        assert_eq!(Work::of_scene(false, true), Work::Motion, "desktops sliding: windows in motion");
        assert_eq!((Work::of_scene(true, false), Work::of_scene(false, false)), (Work::Motion, Work::Scene));
    }

    #[test]
    fn a_held_frame_starts_earlier_when_the_budget_grows() {
        let t0 = Instant::now();
        let mut pace = Pace::default();
        let last = steady(&mut pace, t0, MS, 200);
        let p = pace.plan(Some(last), HZ120, false, last + MS / 10);
        assert!(p.late && pace.held() == Some(p), "{p:?}");
        // A frame measured meanwhile took longer: the same vblank, its budget before it.
        pace.predict.teach(3 * MS, last + MS);
        let budget = pace.budget().unwrap();
        let r = pace.plan(Some(last), HZ120, false, last + 2 * MS);
        assert_eq!(r, Plan { render_at: last + HZ120 - budget, ..p });
        assert_eq!(pace.held(), Some(r));
        // Too late for that: at once, still for the same vblank.
        pace.release();
        let p = pace.plan(Some(last), HZ120, false, last + MS / 10);
        pace.predict.teach(5 * MS, last + MS);
        let now = last + HZ120 - pace.budget().unwrap() + MS / 2;
        let r = pace.plan(Some(last), HZ120, false, now);
        assert_eq!(r, Plan { render_at: now, ..p });
        assert!(pace.held().is_none());
    }

    #[test]
    fn a_frame_queued_as_the_refresh_changed_is_judged_by_nothing() {
        let t0 = Instant::now();
        let mut pace = Pace::default();
        steady(&mut pace, t0, 3 * MS, 200);
        let last = t0 + HZ120 * 200;
        let p = pace.plan(Some(last), HZ120, true, last + MS / 10);
        assert!(p.late, "drawn late, for a vblank it is judged by: {p:?}");
        let frame = pace.queued(p);
        pace.ready(frame, p.render_at + 3 * MS);
        let (tail, budget) = (pace.margin.tail(), pace.budget());
        pace.refresh_changed();
        let shown = p.shown_at.unwrap_or(last + HZ120) + HZ120;
        assert_eq!(pace.presented(shown, HZ120, false), None, "shown a period late at the old pace: no miss");
        assert_eq!((pace.margin.tail(), pace.budget()), (tail, budget), "nothing widened");
        assert!(pace.held().is_none());
    }

    /// Frames of an iGPU at 4K: 2.6–3.4 ms, now and then 5 ms, and the
    /// kernel takes the commit up to `slip` after the GPU is done. Of
    /// 10 000 frames, how many miss their vblank (more in `margin::tests`).
    fn misses(slip: Duration) -> u32 {
        let t0 = Instant::now();
        let mut pace = Pace::default();
        let mut vblank = t0;
        let mut missed = 0;
        let mut seed = 7u64;
        for i in 0..10_000u32 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let noise = (seed >> 33) as f64 / (1u64 << 31) as f64; // 0..1
            let took = if i % 97 == 0 { 5 * MS } else { MS * 26 / 10 + MS.mul_f64(0.8 * noise) };
            let p = pace.plan(Some(vblank), HZ120, false, vblank + MS / 10);
            pace.release();
            let ready = p.render_at + took;
            // As the backend does: queued, then its fence heard.
            let frame = pace.queued(p);
            pace.learn(frame, took, ready);
            pace.ready(frame, ready);
            let aimed = p.shown_at.unwrap();
            // The flip is on its vblank when the kernel took the commit
            // (`slip` after the fence) before the vblank interval starts,
            // 0.4 ms ahead of the stamp.
            let shown = if ready + slip.mul_f64(noise) + MS * 4 / 10 <= aimed { aimed } else { aimed + HZ120 };
            if shown > aimed {
                missed += 1;
            }
            pace.presented(shown, HZ120, false);
            vblank = shown;
        }
        missed
    }

    #[test]
    fn an_igpu_at_4k_misses_less_than_one_frame_in_a_thousand() {
        let fast = misses(Duration::ZERO);
        assert!(fast <= 10, "{fast}");
        // A kernel slower than the margin foresees: the misses widen it.
        let slow = misses(MS * 15 / 10);
        assert!(slow <= 10, "{slow}");
    }

    /// A small client redrawing on every callback (its frames 0.1–0.5 ms)
    /// while another window redraws in full every other frame (3–6.2 ms),
    /// as the frame probe beside Files scrolling on the iGPU at 4K
    /// (live, 2026-10-27: an average of 4 ms and a deviation of 4.6 ms
    /// budgeted 15.8 ms, so every frame was drawn at once — 2P). The
    /// client commits 0.1 ms after its callback on the vblank. Of 6 000
    /// frames: how many missed their vblank, and how long the client's
    /// commits took to the screen.
    fn mixed_frames() -> (u32, Vec<Duration>, Duration) {
        let t0 = Instant::now();
        let mut pace = Pace::default();
        let mut vblank = t0;
        let (mut missed, mut latency) = (0, Vec::new());
        let mut seed = 11u64;
        let mut rand = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        for i in 0..6000u32 {
            let commit = vblank + MS / 10;
            let p = pace.plan(Some(vblank), HZ120, false, commit);
            pace.release();
            assert!((p.late || i == 0) && p.render_at >= commit, "drawn late (once measured), after the commit: {p:?}");
            let took = if i % 2 == 0 { MS * 3 + MS.mul_f64(3.2 * rand()) } else { MS / 10 + MS.mul_f64(0.4 * rand()) };
            let ready = p.render_at + took;
            let frame = pace.queued(p);
            pace.learn(frame, took, ready);
            pace.ready(frame, ready);
            let aimed = p.shown_at.unwrap();
            let shown = if ready + MS * 4 / 10 <= aimed { aimed } else { aimed + HZ120 };
            missed += u32::from(shown > aimed);
            latency.push(shown - commit);
            pace.presented(shown, HZ120, false);
            vblank = shown;
        }
        (missed, latency, pace.budget().unwrap())
    }

    #[test]
    fn a_small_client_beside_a_busy_window_reaches_the_screen_a_period_later() {
        let (missed, mut latency, budget) = mixed_frames();
        // The edge of 6.2 ms frames and the margin come to about a period
        // less the clients' window: capped or not, the frame starts no
        // sooner than that window after the vblank.
        assert!(budget > 6 * MS && budget < HZ120, "the edge, not average + deviations: {budget:?}");
        assert!(missed <= 6, "at most 0.1 %: {missed}");
        latency.sort();
        let p50 = latency[latency.len() / 2];
        assert_eq!(p50, HZ120 - MS / 10, "P − r");
        assert!(latency[latency.len() * 999 / 1000] == HZ120 - MS / 10, "p99.9: {:?}", latency[latency.len() * 999 / 1000]);
    }

    #[test]
    fn a_new_mode_starts_a_new_pace() {
        // At 120 Hz a frame was drawn for the next vblank; the monitor
        // switches to 60 Hz and the flip lands on the new mode's vblank.
        let t0 = Instant::now();
        let mut pace = Pace::default();
        steady(&mut pace, t0, 2 * MS, 200);
        let p = pace.plan(Some(t0), HZ120, false, t0 + MS);
        pace.queued(p);
        let budget = pace.budget();
        let shown = p.shown_at.unwrap() + Duration::from_nanos(16_666_667);
        assert_eq!(pace.clone().presented(shown, Duration::from_nanos(16_666_667), false).map(|l| l.late), Some(1), "judged by the old mode: a miss");
        // What `heads::configure` does on a new mode: nothing judged, nothing widened.
        let mut fresh = Pace::default();
        assert_eq!(fresh.presented(shown, Duration::from_nanos(16_666_667), false), None);
        assert!(fresh.budget().is_none() && budget.is_some(), "measured anew");
    }

    #[test]
    fn on_time_is_on_time_despite_jitter() {
        let t0 = Instant::now();
        assert_eq!(late_by(t0, t0, HZ120), 0);
        assert_eq!(late_by(t0, t0 + MS, HZ120), 0, "a stamp a little off");
        assert_eq!(late_by(t0 + MS, t0, HZ120), 0, "or early");
        assert_eq!(late_by(t0, t0 + HZ120, HZ120), 1);
        assert_eq!(late_by(t0, t0 + HZ120 * 3, HZ120), 3);
    }

    #[test]
    fn variable_refresh_draws_late_while_frames_follow_each_other() {
        let t0 = Instant::now();
        let mut pace = Pace::default();
        steady(&mut pace, t0, 2 * MS, 200);
        let budget = pace.budget().unwrap();
        let last = t0 + HZ120 * 200;
        // Within a period of the last flip the monitor cannot show sooner
        // than a period on: the frame waits for its budget before it.
        let p = pace.plan(Some(last), HZ120, true, last + MS);
        assert_eq!(p, Plan { render_at: last + HZ120 - budget, shown_at: Some(last + HZ120), late: true });
        assert_eq!(pace.held(), Some(p));
    }

    #[test]
    fn variable_refresh_after_a_pause_draws_at_once() {
        let t0 = Instant::now();
        let budget = 3 * MS;
        // The monitor waits for a flip: it shows as soon as it is ready.
        let p = plan(Some(t0), HZ120, Some(budget), false, true, t0 + 40 * MS);
        assert_eq!(p, Plan { render_at: t0 + 40 * MS, shown_at: Some(t0 + 43 * MS), late: false });
        // Too late for a period after the last flip: at once, not a period on.
        let p = plan(Some(t0), HZ120, Some(budget), false, true, t0 + 7 * MS);
        assert_eq!(p, Plan { render_at: t0 + 7 * MS, shown_at: Some(t0 + 10 * MS), late: false });
        // Nothing measured yet: at once, as on a fixed rate.
        let p = plan(Some(t0), HZ120, None, false, true, t0 + MS);
        assert_eq!(p, Plan { render_at: t0 + MS, shown_at: Some(t0 + HZ120), late: false });
    }

    /// A client that draws on each frame callback and commits `render`
    /// later, against a monitor that draws late with `budget`: how long
    /// its commits that reach the screen take to it. Callbacks go out to
    /// every waiting surface at each vblank (`on_vblank`) or right after
    /// each late draw, as `NovaState::send_frames` does.
    fn commit_to_screen(budget: Duration, render: Duration, variable: bool, on_vblank: bool) -> Vec<Duration> {
        let t0 = Instant::now();
        // Twenty periods of late draws, each shown on its vblank.
        let frames: Vec<Plan> = (0..20)
            .map(|i| plan(Some(t0 + HZ120 * i), HZ120, Some(budget), false, variable, t0 + HZ120 * i))
            .inspect(|p| assert!(p.late && p.shown_at.is_some(), "{p:?}"))
            .collect();
        let sends: Vec<Instant> = frames.iter().map(|p| if on_vblank { p.shown_at.unwrap() } else { p.render_at }).collect();
        // The client commits after each callback it hears.
        let mut commits = Vec::new();
        let mut heard = Some(t0);
        while let Some(at) = heard {
            let commit = at + render;
            commits.push(commit);
            heard = sends.iter().copied().find(|&s| s >= commit);
        }
        // A draw shows the latest commit made by its time.
        let mut shown = Vec::new();
        for p in &frames {
            if let Some(&c) = commits.iter().rev().find(|&&c| c <= p.render_at) {
                if shown.last().is_none_or(|&(last, _)| last != c) {
                    shown.push((c, p.shown_at.unwrap() - c));
                }
            }
        }
        shown.into_iter().map(|(_, d)| d).skip(1).collect()
    }

    #[test]
    fn callbacks_on_the_vblank_reach_the_screen_a_period_later() {
        let budget = 3 * MS;
        let render = MS;
        for variable in [false, true] {
            // Callbacks right after the late draw: period + budget − render.
            let after_draw = commit_to_screen(budget, render, variable, false);
            assert!(after_draw.len() > 15 && after_draw.iter().all(|&d| d == HZ120 + budget - render), "{after_draw:?}");
            // On the vblank: the commit makes the late draw of this period.
            let on_vblank = commit_to_screen(budget, render, variable, true);
            assert!(on_vblank.len() > 15 && on_vblank.iter().all(|&d| d == HZ120 - render), "{on_vblank:?}");
        }
        // A client slower than period − budget misses the late draw of its
        // period, but still has a frame on every vblank: two periods less
        // its time. After the draw it would have had a period + budget.
        let slow = 6 * MS;
        let on_vblank = commit_to_screen(budget, slow, false, true);
        assert!(on_vblank.len() > 15 && on_vblank.iter().all(|&d| d == HZ120 * 2 - slow), "{on_vblank:?}");
        let after_draw = commit_to_screen(budget, slow, false, false);
        assert!(after_draw.len() > 15 && after_draw.iter().all(|&d| d == HZ120 + budget - slow), "{after_draw:?}");
    }

    #[test]
    fn a_kernel_stamp_becomes_an_instant() {
        let now = Instant::now();
        let mono = Duration::from_secs(1000);
        assert_eq!(instant_of(mono - 3 * MS, now, mono), now - 3 * MS);
        assert_eq!(instant_of(mono + MS, now, mono), now, "never in the future");
        let real = monotonic_now();
        assert!(real > Duration::ZERO);
    }

    #[test]
    fn next_vblank_is_after_now() {
        let t0 = Instant::now();
        assert_eq!(next_vblank(t0, HZ120, t0), t0 + HZ120);
        assert_eq!(next_vblank(t0, HZ120, t0 + MS), t0 + HZ120);
        assert_eq!(next_vblank(t0 + MS, HZ120, t0), t0 + MS, "a stamp a little ahead of now");
    }

    /// A 1000 Hz mouse moving for a second on a 120 Hz monitor, through
    /// the loop's steps: each motion is read, then a due frame is drawn at
    /// once or held for its time ([`Pace::plan`]), a queued one waits for
    /// its vblank. Every vblank shows a frame, and every motion is on the
    /// first vblank whose draw had not started when it came: at most a
    /// period and the pointer's budget after it.
    #[test]
    fn a_moving_mouse_is_on_the_first_vblank_it_can_make() {
        let t0 = Instant::now();
        let mut pace = Pace::default();
        let start = steady(&mut pace, t0, MS * 3 / 10, 100);
        let budget = pace.budget().unwrap();
        let end = start + Duration::from_secs(1);
        let mut last_vblank = start;
        // The queued frame: the vblank it is for, the first and the last
        // motion it draws.
        let mut queued: Option<(Instant, Instant, Instant)> = None;
        // The first and the last motion not drawn yet, and the held frame's wake.
        let (mut waiting, mut wake) = (None::<(Instant, Instant)>, None::<Instant>);
        let mut next_event = start + MS / 3;
        let (mut shown, mut worst, mut fresh) = (0u32, Duration::ZERO, Duration::ZERO);
        loop {
            let t = [Some(next_event), wake, queued.map(|(aim, ..)| aim)].into_iter().flatten().min().unwrap();
            if t > end {
                break;
            }
            if let Some((aim, first, last)) = queued.filter(|&(aim, ..)| aim == t) {
                assert_eq!(aim - last_vblank, HZ120, "a vblank went by without a frame");
                queued = None;
                last_vblank = aim;
                pace.called(aim);
                (shown, worst, fresh) = (shown + 1, worst.max(aim - first), fresh.max(aim - last));
            } else if wake == Some(t) {
                wake = None;
            } else {
                waiting = Some((waiting.map_or(t, |(first, _)| first), t));
                next_event += MS;
            }
            // After the dispatch: the frame, if due and nothing is queued.
            if let (None, Some((first, last))) = (queued, waiting) {
                let plan = pace.plan(Some(last_vblank), HZ120, false, t);
                if plan.render_at > t {
                    wake = Some(plan.render_at);
                } else {
                    pace.release();
                    pace.queued(plan);
                    queued = Some((plan.shown_at.unwrap(), first, last));
                    waiting = None;
                }
            }
        }
        assert!(shown >= 119, "{shown} frames in a second");
        assert!(worst <= HZ120 + budget, "worst {worst:?}, budget {budget:?}");
        // The cursor on screen is never older than the budget and a motion's
        // gap (a millisecond): the draw takes the motions up to its start.
        assert!(fresh <= budget + MS, "fresh {fresh:?}, budget {budget:?}");
    }

    /// With variable refresh, a motion after a pause is drawn at once and
    /// shown by its budget: the monitor waits for the frame.
    #[test]
    fn a_motion_after_a_pause_shows_at_once_with_variable_refresh() {
        let t0 = Instant::now();
        let mut pace = Pace::default();
        let at = steady(&mut pace, t0, MS * 3 / 10, 100);
        let budget = pace.budget().unwrap();
        let motion = at + Duration::from_millis(500);
        let p = pace.plan(Some(at), HZ120, true, motion);
        assert_eq!(p, Plan { render_at: motion, shown_at: Some(motion + budget), late: false });
        // On a fixed rate it waits for the next vblank's late draw.
        let p = Pace::plan(&mut pace.clone(), Some(at), HZ120, false, motion);
        assert!(p.late && p.shown_at.unwrap() - motion <= HZ120, "{p:?}");
    }

    /// The cursor's frames for pointer motions at `events` on a 120 Hz
    /// monitor, through the loop's steps ([`a_moving_mouse_is_on_the_first_vblank_it_can_make`]):
    /// each motion is read, a due frame is drawn — at once if the motion came
    /// alone ([`alone`]) and `by_rate`, else late — and shows on its vblank
    /// (variable refresh: when ready, a period after the last flip at the
    /// soonest). A cursor frame costs `cost`: 0.3 ms on the cursor plane,
    /// 2.5 ms live while the hands' halo is redrawn with it. The age of the
    /// first and of the last motion each frame shows. The first motion
    /// comes `ahead` before a vblank.
    fn cursor_frames(events: &[Instant], by_rate: bool, variable: bool, cost: Duration, ahead: Duration) -> Vec<(Duration, Duration)> {
        let mut pace = Pace::default();
        let t0 = events[0] + ahead - Duration::from_secs(1);
        let mut last_vblank = steady(&mut pace, t0, cost, 100).min(events[0]);
        let (mut queued, mut waiting, mut wake) = (None::<(Instant, Instant, Instant)>, None::<(Instant, Instant)>, None::<Instant>);
        let (mut next, mut prev, mut gap) = (0, Instant::now(), None::<Duration>);
        let mut shown = Vec::new();
        loop {
            let t = [events.get(next).copied(), wake, queued.map(|(at, ..)| at)].into_iter().flatten().min();
            let Some(t) = t else { break };
            if let Some((at, first, last)) = queued.filter(|&(at, ..)| at == t) {
                queued = None;
                last_vblank = at;
                pace.called(at);
                shown.push((at - first, at - last));
            } else if wake == Some(t) {
                wake = None;
            } else {
                gap = (next > 0).then(|| t - prev);
                prev = t;
                waiting = Some((waiting.map_or(t, |(first, _)| first), t));
                next += 1;
            }
            if let (None, Some((first, last))) = (queued, waiting) {
                let a = by_rate && alone(gap, prev, Some(last_vblank), HZ120);
                let plan = match a {
                    true => pace.at_once(Some(last_vblank), HZ120, variable, t),
                    false => pace.plan(Some(last_vblank), HZ120, variable, t),
                };
                if plan.render_at > t {
                    wake = Some(plan.render_at);
                } else {
                    pace.release();
                    pace.queued(plan);
                    let ready = t + cost;
                    let at = match variable {
                        true => ready.max(last_vblank + HZ120),
                        false => next_vblank(last_vblank, HZ120, ready),
                    };
                    queued = Some((at, first, last));
                    waiting = None;
                }
            }
        }
        shown
    }

    fn stats(ages: impl Iterator<Item = Duration>) -> (Duration, Duration) {
        let mut v: Vec<Duration> = ages.collect();
        v.sort();
        let avg = v.iter().sum::<Duration>() / v.len() as u32;
        (avg, v[v.len() * 95 / 100])
    }

    /// The agent's hands move the pointer a step every 8 ms (a person's
    /// pace), a little faster than the 120 Hz frames: most steps come while
    /// the frame of the one before is queued, wait for its flip either way
    /// and are drawn late; the few that come to a free monitor move it at
    /// once. Never worse than drawing all late; p95 within a period and the
    /// budget. What makes the hands' cursor slow live is the frame's cost
    /// (the halo, 2.5 ms, in the picture): avg 7.9 ms against 5.7 at 0.3 ms.
    #[test]
    fn a_step_that_comes_alone_moves_the_cursor_at_once() {
        let t0 = Instant::now() + Duration::from_secs(2);
        let steps: Vec<Instant> = (0..240).map(|i| t0 + MS * 8 * i + Duration::from_micros(37 * (i % 7) as u64)).collect();
        for (variable, cost) in [(false, MS * 3 / 10), (true, MS * 3 / 10), (false, MS * 5 / 2), (true, MS * 5 / 2)] {
            let (avg, p95) = stats(cursor_frames(&steps, true, variable, cost, Duration::ZERO).iter().map(|&(first, _)| first));
            let (late_avg, late_p95) = stats(cursor_frames(&steps, false, variable, cost, Duration::ZERO).iter().map(|&(first, _)| first));
            let at = format!("variable {variable}, cost {cost:?}: at once {avg:?} p95 {p95:?}, late {late_avg:?} p95 {late_p95:?}");
            assert!(avg <= late_avg && p95 <= late_p95, "{at}");
            // A step that comes while the frame before is queued waits for it:
            // a period and the budget at most.
            assert!(p95 <= HZ120 + cost + MARGIN + MS / 2, "{at}");
        }
    }

    /// The first motion after a rest that comes inside the late draw's
    /// budget before a vblank still makes it, moved at once: drawn late it
    /// would wait a period more.
    #[test]
    fn a_motion_after_a_rest_makes_the_next_vblank() {
        let t0 = Instant::now() + Duration::from_secs(2);
        let cost = MS * 5 / 2;
        // 3 ms before a vblank: inside the budget (2.5 + 1 ms), in time for a frame of 2.5 ms.
        let at = [t0];
        let now = cursor_frames(&at, true, false, cost, MS * 3)[0].0;
        let late = cursor_frames(&at, false, false, cost, MS * 3)[0].0;
        assert!(now < late, "at once {now:?}, late {late:?}");
        assert!(late >= HZ120, "late waited a period more: {late:?}");
    }

    /// A 1000 Hz mouse is a stream: still drawn late, so the cursor on
    /// screen is a budget old, not a period (at once it would show the
    /// first motion after each vblank: the cursor would trail the hand).
    #[test]
    fn a_stream_of_motions_is_drawn_late_and_fresh() {
        let t0 = Instant::now() + Duration::from_secs(2);
        let mouse: Vec<Instant> = (0..1000).map(|i| t0 + MS * i + MS / 3).collect();
        for variable in [false, true] {
            let frames = cursor_frames(&mouse, true, variable, MS * 3 / 10, Duration::ZERO);
            // The first frame shows the motion after the rest, at once; the
            // last the one the stream ended with.
            let fresh = frames[1..frames.len() - 1].iter().map(|&(_, last)| last).max().unwrap();
            assert!(fresh <= 2 * MS + MS / 2, "variable {variable}: the cursor {fresh:?} old");
            assert!(frames.len() >= 119, "variable {variable}: {} frames", frames.len());
        }
        let t = Instant::now();
        assert!(alone(None, t, None, HZ120) && alone(Some(MS * 5), t, Some(t - MS), HZ120));
        assert!(!alone(Some(MS), t, None, HZ120), "a stream");
        assert!(!alone(None, t - MS, Some(t), HZ120), "it waited for a flip");
    }

    /// Early callbacks go out the lead before the next late draw: the
    /// period less the budget less the lead after the vblank; at once when
    /// that frame is drawn at once or the lead does not fit.
    #[test]
    fn early_callbacks_come_their_lead_before_the_late_draw() {
        let t0 = Instant::now();
        let lead = 2 * MS;
        let budget = Some(3 * MS + MS / 2);
        assert_eq!(early_at(t0, HZ120, budget, false, lead, t0), Some(t0 + HZ120 - 3 * MS - MS / 2 - lead));
        assert_eq!(early_at(t0, HZ120, budget, true, lead, t0), Some(t0 + HZ120 - 3 * MS - MS / 2 - lead), "variable refresh: the same, a period after the flip");
        assert_eq!(early_at(t0, HZ120, Some(7 * MS), false, lead, t0), Some(t0), "no room for the lead: at once");
        assert_eq!(early_at(t0, HZ120, None, false, lead, t0), None, "nothing measured: drawn at once, heard on the vblank");
    }
}
