// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How much of the shell's look the GPU can carry, learned from how its
//! frames land: a governor that steps the look down when frames miss their
//! vblank and back up after a long clean run (issue #1627).
//!
//! The same idea as a game engine's dynamic resolution (Unity HDRP counts
//! groups of frames over and under the target, with a longer count to go
//! up than down): it counts **frames**, never time. A screen that stands
//! still gives it no samples and wakes nothing; a rare missed frame (an
//! app's first draw, a window opening) is a few in [`WINDOW`] and does not
//! move it. KWin leaves blur to the person; its users on weak cards turn
//! it off by hand (KDE bug 507501 asks for a cheaper blur there) — here
//! NovaOS does it by itself, and says so in its log.
//!
//! The levels ([`Quality`]), dearest first: everything; glass that no
//! longer follows the wallpaper's drift; glass without its blur (a matte
//! fill, as on a virtual machine's GPU); and that with nothing moving on
//! its own (no twinkling stars, drifting waves or agent's light).

use serde::{Deserialize, Serialize};

/// How much of the look is drawn, dearest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// All of it.
    #[default]
    Full,
    /// Glass keeps its blur but is not made again for the wallpaper's
    /// drift: every few seconds a drift step made all the glass over the
    /// wallpaper again in one frame.
    Frugal,
    /// Glass without its blur: a matte fill of its colour.
    Plain,
    /// Plain glass, and nothing moves on its own: the stars, the waves and
    /// the agent's light hold still.
    Still,
}

impl Quality {
    /// The level by its number on the wire (`nova_frame_manager_v1.quality`);
    /// a number from a newer compositor is the cheapest level known.
    pub fn from_wire(n: u32) -> Quality {
        match n {
            0 => Quality::Full,
            1 => Quality::Frugal,
            2 => Quality::Plain,
            _ => Quality::Still,
        }
    }

    /// Its number on the wire.
    pub fn wire(self) -> u32 {
        self as u32
    }

    /// The level's name in logs, profiles and the state file.
    pub fn name(self) -> &'static str {
        ["full", "frugal", "plain", "still"][self as usize]
    }

    /// Glass shows what is under it, blurred.
    pub fn blurs(self) -> bool {
        self <= Quality::Frugal
    }

    /// Glass is made again as the wallpaper drifts under it.
    pub fn follows_drift(self) -> bool {
        self == Quality::Full
    }

    /// Things move on their own (the wallpaper's stars and waves, the
    /// agent's light).
    pub fn moves(self) -> bool {
        self != Quality::Still
    }

    fn cheaper(self) -> Option<Quality> {
        (self != Quality::Still).then(|| Quality::from_wire(self.wire() + 1))
    }

    fn dearer(self) -> Option<Quality> {
        self.wire().checked_sub(1).map(Quality::from_wire)
    }
}

/// How many of the latest frames are judged: three seconds of motion at
/// 60 Hz, a second and a half at 120. Long enough that one hitch (a
/// window's first frame, an app's launch: a few frames late in a row) is a
/// small part of it; short enough that a card that cannot keep up is
/// helped within seconds of moving things.
pub const WINDOW: usize = 180;

/// More than this many of [`WINDOW`] late steps the look down: a quarter.
/// The pacing keeps misses rare on a GPU that copes (its margin grows on
/// each miss, `frame/clock/margin.rs`): live on the amdgpu at 4K they stay
/// under a few percent, under load too; a quarter is a card that misses
/// every fourth frame of every motion, which anyone sees as stutter.
pub const DOWN_LATE: usize = WINDOW / 4;

/// At most this many of [`WINDOW`] late is a clean run: under 2 %, one
/// hitch's worth.
pub const CLEAN_LATE: usize = 3;

/// Clean frames in a row before the first step back up: ten [`WINDOW`]s,
/// half a minute of motion at 60 Hz. Going up costs a window of stutter if
/// the card still cannot carry it, so it is tried rarely.
pub const CLIMB_FIRST: u32 = 10 * WINDOW as u32;

/// The longest wait for a step up, in first waits: each step up that had
/// to come down again doubles the wait (as a back-off), up to sixteen
/// times the first — about eight minutes of motion. The look then does not
/// rock between two levels a card sits on the edge of.
pub const CLIMB_MOST: u32 = 16;

/// One frame heard: whether it came on screen after the vblank it was
/// drawn for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub late: bool,
}

/// A change of level, with what it was judged on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub from: Quality,
    pub to: Quality,
    /// Late frames of the last `of`.
    pub late: usize,
    pub of: usize,
}

/// The latest [`WINDOW`] frames, whether each was late.
#[derive(Debug, Clone)]
struct Window {
    late: [bool; WINDOW],
    next: usize,
    filled: usize,
    count: usize,
}

impl Default for Window {
    fn default() -> Self {
        Self { late: [false; WINDOW], next: 0, filled: 0, count: 0 }
    }
}

impl Window {
    fn push(&mut self, late: bool) {
        if self.filled == WINDOW {
            self.count -= usize::from(self.late[self.next]);
        } else {
            self.filled += 1;
        }
        self.late[self.next] = late;
        self.count += usize::from(late);
        self.next = (self.next + 1) % WINDOW;
    }

    fn full(&self) -> bool {
        self.filled == WINDOW
    }
}

/// The governor: the level now and what it heard since it last changed.
#[derive(Debug, Clone)]
pub struct Governor {
    level: Quality,
    /// The person asked for the blur (`glass.blur_in_vm`): the look stays
    /// whole whatever the frames do.
    pinned: bool,
    window: Window,
    /// Clean frames in a row ([`CLEAN_LATE`]).
    clean: u32,
    /// Clean frames needed for the first step up ([`CLIMB_FIRST`]).
    climb_first: u32,
    /// Clean frames needed for the next step up.
    climb_after: u32,
    /// The last change was a step up: a step down now doubles the wait.
    climbed: bool,
}

impl Default for Governor {
    fn default() -> Self {
        Self::new(Quality::Full)
    }
}

impl Governor {
    /// A governor that starts at `level`: what this GPU was left at last
    /// time, so a weak machine does not stutter its way down at each login.
    pub fn new(level: Quality) -> Self {
        Self { level, pinned: false, window: Window::default(), clean: 0, climb_first: CLIMB_FIRST, climb_after: CLIMB_FIRST, climbed: false }
    }

    /// The same, the first step up after `frames` clean frames instead of
    /// [`CLIMB_FIRST`] (checks, which cannot animate for half a minute).
    pub fn climbing_after(mut self, frames: u32) -> Self {
        self.climb_first = frames.max(1);
        self.climb_after = self.climb_first;
        self
    }

    /// Clean frames the first step up waits for.
    pub fn climb_first(&self) -> u32 {
        self.climb_first
    }

    /// The level to draw at now.
    pub fn level(&self) -> Quality {
        if self.pinned {
            Quality::Full
        } else {
            self.level
        }
    }

    /// Pin the whole look (the person asked for the blur) or let the frames
    /// choose again. A change of the level to draw at comes back.
    pub fn pin(&mut self, pinned: bool) -> Option<Quality> {
        let before = self.level();
        self.pinned = pinned;
        self.window = Window::default();
        self.clean = 0;
        (self.level() != before).then(|| self.level())
    }

    /// One frame landed. A step of the level comes back when it changed.
    pub fn heard(&mut self, sample: Sample) -> Option<Step> {
        if self.pinned {
            return None;
        }
        self.window.push(sample.late);
        if !self.window.full() {
            return None;
        }
        let (late, of) = (self.window.count, WINDOW);
        if late > DOWN_LATE {
            let to = self.level.cheaper()?;
            if std::mem::take(&mut self.climbed) {
                self.climb_after = (self.climb_after * 2).min(self.climb_first * CLIMB_MOST);
            }
            return Some(self.go(to, late, of));
        }
        if late > CLEAN_LATE {
            self.clean = 0;
            return None;
        }
        self.clean += 1;
        if self.clean < self.climb_after {
            return None;
        }
        let to = self.level.dearer()?;
        self.climbed = true;
        Some(self.go(to, late, of))
    }

    fn go(&mut self, to: Quality, late: usize, of: usize) -> Step {
        let from = std::mem::replace(&mut self.level, to);
        // The new level is judged on its own frames.
        self.window = Window::default();
        self.clean = 0;
        Step { from, to, late, of }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed `n` frames, every `every`-th late (0: none), and return the steps.
    fn feed(g: &mut Governor, n: usize, every: usize) -> Vec<Step> {
        (0..n).filter_map(|i| g.heard(Sample { late: every > 0 && i % every == 0 })).collect()
    }

    #[test]
    fn a_rare_miss_keeps_the_look() {
        let mut g = Governor::default();
        // One late in fifty, for ten thousand frames: hitches, not a slow card.
        assert!(feed(&mut g, 10_000, 50).is_empty());
        // A burst of ten late in a row, then clean.
        let mut steps = (0..10).filter_map(|_| g.heard(Sample { late: true })).count();
        steps += feed(&mut g, 2_000, 0).len();
        assert_eq!(steps, 0);
        assert_eq!(g.level(), Quality::Full);
    }

    #[test]
    fn steady_misses_step_down_within_a_window() {
        let mut g = Governor::default();
        // Every third frame late: a third of the window.
        let mut at = None;
        for i in 0..WINDOW {
            if let Some(step) = g.heard(Sample { late: i % 3 == 0 }) {
                at = Some((i, step));
                break;
            }
        }
        let (i, step) = at.expect("steps down");
        assert_eq!(i, WINDOW - 1, "judged once the window is full");
        assert_eq!((step.from, step.to, step.of), (Quality::Full, Quality::Frugal, WINDOW));
        assert_eq!(step.late, WINDOW / 3);
        // Still missing: one level per window, down to the cheapest.
        let steps = feed(&mut g, 10 * WINDOW, 2);
        assert_eq!(steps.iter().map(|s| s.to).collect::<Vec<_>>(), [Quality::Plain, Quality::Still]);
        assert_eq!(g.level(), Quality::Still);
    }

    #[test]
    fn misses_just_under_a_quarter_do_not_step_down() {
        let mut g = Governor::default();
        let pattern = |i: usize| i % WINDOW < DOWN_LATE;
        assert!((0..5 * WINDOW).all(|i| g.heard(Sample { late: pattern(i) }).is_none()));
        assert_eq!(g.level(), Quality::Full);
    }

    #[test]
    fn the_look_comes_back_after_a_long_clean_run_one_level_at_a_time() {
        let mut g = Governor::new(Quality::Plain);
        // Not before the window fills and the run is long.
        assert!(feed(&mut g, WINDOW + CLIMB_FIRST as usize - 2, 0).is_empty());
        let step = feed(&mut g, 1, 0);
        assert_eq!(step.len(), 1);
        assert_eq!((step[0].from, step[0].to), (Quality::Plain, Quality::Frugal));
        // The next level waits for a run of its own.
        assert!(feed(&mut g, WINDOW + CLIMB_FIRST as usize - 2, 0).is_empty());
        assert_eq!(feed(&mut g, 1, 0)[0].to, Quality::Full);
        // At the top it stays.
        assert!(feed(&mut g, 50_000, 0).is_empty());
    }

    #[test]
    fn a_step_up_that_fails_waits_twice_as_long_next_time() {
        let mut g = Governor::new(Quality::Frugal);
        let first = WINDOW + CLIMB_FIRST as usize - 1;
        assert_eq!(feed(&mut g, first, 0).last().map(|s| s.to), Some(Quality::Full));
        // Full is too dear: back down within a window.
        assert_eq!(feed(&mut g, WINDOW, 2).last().map(|s| s.to), Some(Quality::Frugal));
        // The same clean run is not enough now…
        assert!(feed(&mut g, first, 0).is_empty());
        // …twice of it is.
        assert_eq!(feed(&mut g, CLIMB_FIRST as usize, 0).last().map(|s| s.to), Some(Quality::Full));
        // And the wait never grows past its cap.
        for _ in 0..10 {
            feed(&mut g, WINDOW, 2);
            feed(&mut g, WINDOW + (CLIMB_FIRST * CLIMB_MOST) as usize, 0);
        }
        assert_eq!(g.climb_after, CLIMB_FIRST * CLIMB_MOST);
    }

    #[test]
    fn misses_in_a_clean_run_start_it_again() {
        let mut g = Governor::new(Quality::Plain);
        feed(&mut g, WINDOW + CLIMB_FIRST as usize / 2, 0);
        // A patch of 10 % late: not enough to step down, enough to spoil the run.
        assert!(feed(&mut g, WINDOW, 10).is_empty());
        assert!(feed(&mut g, CLIMB_FIRST as usize / 2 + 10, 0).is_empty(), "the run started again");
        assert_eq!(g.level(), Quality::Plain);
    }

    #[test]
    fn a_pinned_look_stays_whole() {
        let mut g = Governor::new(Quality::Plain);
        assert_eq!(g.pin(true), Some(Quality::Full), "the person asked for the blur");
        assert!(feed(&mut g, 10 * WINDOW, 2).is_empty());
        assert_eq!(g.level(), Quality::Full);
        assert_eq!(g.pin(true), None, "already pinned");
        // Let go: the level it had, judged on new frames.
        assert_eq!(g.pin(false), Some(Quality::Plain));
    }

    #[test]
    fn levels_say_what_they_draw() {
        assert!(Quality::Full.blurs() && Quality::Full.follows_drift() && Quality::Full.moves());
        assert!(Quality::Frugal.blurs() && !Quality::Frugal.follows_drift());
        assert!(!Quality::Plain.blurs() && Quality::Plain.moves());
        assert!(!Quality::Still.blurs() && !Quality::Still.moves());
        for q in [Quality::Full, Quality::Frugal, Quality::Plain, Quality::Still] {
            assert_eq!(Quality::from_wire(q.wire()), q);
        }
        assert_eq!(Quality::from_wire(9), Quality::Still, "a newer compositor's level: the cheapest known");
    }
}
