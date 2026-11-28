// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new mode on trial: shown at once, kept only when the user confirms
//! it within [`TRIAL`], otherwise the monitor goes back to what it ran
//! before (GNOME and KDE ask the same way). A monitor that cannot show the
//! new mode stays dark only until the deadline: nothing but «Оставить»
//! keeps it, and every change to that monitor meanwhile joins the trial
//! ([`meets`]) — going back undoes the mode and the scale together.
//!
//! While on trial the user can flip between the new mode and the one
//! before ([`Trial::flip`]) to compare them on the same screen, and keep
//! whichever shows. Each flip is a modeset and counts down afresh: a mode
//! that shows nothing still goes back by itself, to the one before.

use super::OutputSettings;
use std::time::{Duration, Instant};

/// How long a mode on trial waits for «Оставить», counted afresh after
/// every change and flip. Why: a mode the monitor cannot show leaves it
/// dark, and nothing else would bring the picture back. What it cuts: a
/// trial nobody answered — the monitor goes back to the mode before, which
/// it showed. Long enough for a modeset (a monitor blanks for 1–3 s,
/// HDMI sinks resyncing the slowest) plus a look and a click; GNOME waits
/// 20 s, KDE 15 s. A loaded machine does not matter: the timer runs on the
/// compositor's own loop, and the modeset itself is done before it starts.
/// Who sees it: the user, as the countdown in the ringed group; when it
/// runs out the old mode is back and they can try again.
pub const TRIAL: Duration = Duration::from_secs(15);

/// The side of a comparison not on screen: its settings.json entry and
/// how Settings names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Hidden {
    pub entry: Option<OutputSettings>,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trial {
    /// The connector of the monitor on trial.
    pub output: String,
    /// The settings.json key the change went to.
    pub key: String,
    /// What that key held before: put back on revert (`None`: no entry).
    pub before: Option<OutputSettings>,
    pub deadline: Instant,
    /// The other mode of the comparison, off screen.
    pub hidden: Hidden,
    /// The mode before is the one on screen (flipped back to it).
    pub showing_before: bool,
}

impl Trial {
    /// A new mode tried on `output`; `before` is what `key` held and
    /// `label` names the mode it ran.
    pub fn new(output: String, key: String, before: Option<OutputSettings>, label: String, now: Instant) -> Self {
        let hidden = Hidden { entry: before.clone(), label };
        Self { output, key, before, deadline: now + TRIAL, hidden, showing_before: false }
    }

    /// Something changed on its monitor: the countdown starts again.
    pub fn renew(&mut self, now: Instant) {
        self.deadline = now + TRIAL;
    }

    /// To the other mode: `shown` is what the key holds now and `label`
    /// names it; returns the entry to put there. Counts down afresh.
    pub fn flip(&mut self, shown: Option<OutputSettings>, label: String, now: Instant) -> Option<OutputSettings> {
        let other = std::mem::replace(&mut self.hidden, Hidden { entry: shown, label });
        self.showing_before = !self.showing_before;
        self.renew(now);
        other.entry
    }

    /// Whole seconds left, counted up: 15 just after the change, 1 in its last second.
    pub fn seconds_left(&self, now: Instant) -> u32 {
        let left = self.deadline.saturating_duration_since(now);
        left.as_secs() as u32 + u32::from(left.subsec_nanos() != 0)
    }

    /// When the countdown shown changes next: the next whole second, or the deadline.
    pub fn next_tick(&self, now: Instant) -> Instant {
        let after_tick = self.seconds_left(now).saturating_sub(1);
        (self.deadline - Duration::from_secs(u64::from(after_tick))).max(now)
    }
}

/// What a change to `output` does to the trial running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meets {
    /// No trial: a new mode starts one, anything else is saved.
    Nothing,
    /// Its monitor: the change joins the trial, which counts down afresh
    /// and still goes back to what was there before it.
    Joins,
    /// Another monitor's mode on trial: this trial goes back first.
    Reverts,
    /// Another monitor's scale or refresh: the trial runs on untouched.
    Leaves,
}

/// What a change to `output` (a new mode when `mode`) does to `trial`.
pub fn meets(trial: Option<&Trial>, output: &str, mode: bool) -> Meets {
    match trial {
        None => Meets::Nothing,
        Some(t) if t.output == output => Meets::Joins,
        Some(_) if mode => Meets::Reverts,
        Some(_) => Meets::Leaves,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_keep_ends_a_trial_and_its_monitor_changes_join_it() {
        let t0 = Instant::now();
        let t = Trial::new("HDMI-A-1".into(), "G8".into(), Some(OutputSettings { scale: Some(2.0), ..Default::default() }), "A".into(), t0);
        // 4K@120 on trial, then 150 %: the scale joins it, it is not «Оставить».
        assert_eq!(meets(Some(&t), "HDMI-A-1", false), Meets::Joins);
        assert_eq!(meets(Some(&t), "HDMI-A-1", true), Meets::Joins);
        assert_eq!(meets(Some(&t), "DP-1", false), Meets::Leaves);
        assert_eq!(meets(Some(&t), "DP-1", true), Meets::Reverts);
        assert_eq!(meets(None, "HDMI-A-1", false), Meets::Nothing);
    }

    fn entry(mode: &str, scale: f64) -> Option<OutputSettings> {
        Some(OutputSettings { mode: Some(mode.into()), scale: Some(scale), ..Default::default() })
    }

    /// A: 3840x2160@60 at 150 %; B, tried: 3840x2160@120 at 175 %. The
    /// key holds what is shown; flips put the other entry there.
    fn compare() -> (Trial, Option<OutputSettings>, Instant) {
        let t0 = Instant::now();
        let t = Trial::new("HDMI-A-1".into(), "G8".into(), entry("3840x2160@60", 1.5), "60 Гц, 150 %".into(), t0);
        (t, entry("3840x2160@120", 1.75), t0)
    }

    #[test]
    fn comparing_then_keeping_b_keeps_b() {
        let (mut t, mut shown, t0) = compare();
        shown = t.flip(shown, "120 Гц, 175 %".into(), t0 + Duration::from_secs(3));
        assert_eq!((shown.clone(), t.showing_before, t.hidden.label.as_str()), (entry("3840x2160@60", 1.5), true, "120 Гц, 175 %"));
        shown = t.flip(shown, "60 Гц, 150 %".into(), t0 + Duration::from_secs(6));
        assert_eq!((shown.clone(), t.showing_before), (entry("3840x2160@120", 1.75), false));
        // «Оставить этот»: what the key holds now stays; `before` is not used.
        assert_eq!(shown, entry("3840x2160@120", 1.75));
    }

    #[test]
    fn cancelling_from_either_side_brings_a_back_with_its_scale() {
        let (mut t, shown, t0) = compare();
        // On B, then A, then B again, the scale of B changed meanwhile: back is A as it was.
        let a = t.flip(entry("3840x2160@120", 2.0), "120 Гц, 200 %".into(), t0);
        let _b = t.flip(a, "60 Гц, 150 %".into(), t0);
        assert_eq!(t.before, entry("3840x2160@60", 1.5));
        assert!(shown.is_some());
    }

    #[test]
    fn silence_after_a_flip_still_goes_back_at_the_deadline() {
        let (mut t, shown, t0) = compare();
        let flipped = t0 + Duration::from_secs(10);
        t.flip(shown, "120 Гц, 175 %".into(), flipped);
        assert_eq!(t.deadline, flipped + TRIAL, "a flip is a modeset: the countdown starts again");
        assert_eq!(t.seconds_left(flipped + TRIAL), 0, "then the trial runs out and reverts to `before`");
        assert_eq!(t.before, entry("3840x2160@60", 1.5));
    }

    #[test]
    fn countdown_ticks_on_the_second_boundary_even_between_milliseconds() {
        let t0 = Instant::now();
        let t = Trial::new("HDMI-A-1".into(), "Dell 1".into(), None, String::new(), t0);
        let half_ms = Duration::from_micros(500);
        let before_first_tick = t0 + Duration::from_secs(1) - half_ms;
        assert_eq!(t.seconds_left(before_first_tick), 15);
        assert_eq!(t.next_tick(before_first_tick), t0 + Duration::from_secs(1));
        assert_eq!(t.seconds_left(t.deadline - half_ms), 1);
        assert_eq!(t.next_tick(t.deadline - half_ms), t.deadline);
    }

    #[test]
    fn the_countdown_counts_whole_seconds_to_the_deadline() {
        let t0 = Instant::now();
        let t = Trial::new("HDMI-A-1".into(), "Dell 1".into(), None, String::new(), t0);
        assert_eq!(t.seconds_left(t0), 15);
        assert_eq!(t.seconds_left(t0 + Duration::from_millis(14_200)), 1);
        assert_eq!(t.seconds_left(t0 + TRIAL), 0);
        assert_eq!(t.next_tick(t0 + Duration::from_millis(14_200)), t0 + TRIAL);
        assert_eq!(t.next_tick(t0 + Duration::from_millis(500)), t0 + Duration::from_millis(1000));
        assert_eq!(t.next_tick(t0), t0 + Duration::from_secs(1));
    }
}
