// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which frames of a recording a model looks at — the rules alone, no
//! pixels in them. A model reading a recording needs the moments where
//! something happened, not 30 pictures a second: the screen once it
//! settled after each gesture of the agent, at its marks and steps, after
//! a big change (a window opened, a page turned), and during a long
//! movement (a video, a progress bar) one picture every so often. Over a
//! budget the least telling go first, evenly.

use super::events::{Event, Kind};
use serde::Serialize;

/// A frame of the recording as the rules see it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    /// Milliseconds from the start of the recording.
    pub t: u64,
    /// The share of the picture that differs from the frame before (1 for
    /// the first).
    pub share: f64,
}

/// Why a frame was picked, from the least telling to the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Something keeps moving: a picture every [`Rules::every_ms`].
    Interval,
    /// Much of the screen changed.
    Scene,
    /// The first picture.
    Start,
    /// The last picture.
    End,
    /// The screen once it settled after a gesture.
    Action,
    /// The screen as a step began.
    Step,
    /// The screen when the agent marked the moment.
    Mark,
}

impl Reason {
    fn of(kind: Kind) -> Self {
        match kind {
            Kind::Action => Reason::Action,
            Kind::Mark => Reason::Mark,
            Kind::Step => Reason::Step,
        }
    }

    /// How the timeline names it.
    pub fn word(self) -> &'static str {
        match self {
            Reason::Interval => "движение",
            Reason::Scene => "смена экрана",
            Reason::Start => "начало",
            Reason::End => "конец",
            Reason::Action => "после действия",
            Reason::Step => "шаг",
            Reason::Mark => "метка",
        }
    }
}

/// How frames are picked.
#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    /// While the screen keeps changing, a picture at least this often.
    pub every_ms: u64,
    /// A change of this share of the picture is a new scene.
    pub scene_share: f64,
    /// Smaller changes do not count as movement (a blinking caret).
    pub min_share: f64,
    /// After a gesture or a new scene, the screen is looked at once it
    /// settles: no frame for this long…
    pub quiet_ms: u64,
    /// …or this long after, whichever comes first.
    pub settle_ms: u64,
    /// Pictures at most; 0: no limit.
    pub max_frames: usize,
    /// Only this part of the recording, ms from its start.
    pub from_ms: u64,
    pub to_ms: u64,
}

impl Default for Rules {
    fn default() -> Self {
        Self { every_ms: 1000, scene_share: 0.2, min_share: 0.002, quiet_ms: 300, settle_ms: 2000, max_frames: 60, from_ms: 0, to_ms: u64::MAX }
    }
}

/// A picked frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    /// Its index in the frames.
    pub frame: usize,
    /// Why, the most telling first.
    pub reasons: Vec<Reason>,
}

impl Pick {
    fn rank(&self) -> Reason {
        self.reasons.first().copied().unwrap_or(Reason::Interval)
    }
}

/// The frames of `frames` (in time order) worth a look, in time order.
pub fn pick(frames: &[Moment], events: &[Event], rules: &Rules) -> Vec<Pick> {
    let Some(last) = frames.len().checked_sub(1) else { return Vec::new() };
    let (from, to) = (rules.from_ms, rules.to_ms.max(rules.from_ms));
    let inside = |i: usize| (from..=to).contains(&frames[i].t);
    // The frame on screen at `t`: the last one taken by then.
    let shown = |t: u64| frames.iter().rposition(|f| f.t <= t).unwrap_or(0);
    let mut picked: Vec<Option<Vec<Reason>>> = vec![None; frames.len()];
    fn add(picked: &mut [Option<Vec<Reason>>], i: usize, why: Reason) {
        picked[i].get_or_insert_with(Vec::new).push(why);
    }

    add(&mut picked, shown(from), Reason::Start);
    add(&mut picked, shown(to).min(last), Reason::End);
    for e in events.iter().filter(|e| (from..=to).contains(&e.t)) {
        let i = match e.kind {
            // A gesture shows in the frames that follow it.
            Kind::Action => frames.iter().position(|f| f.t > e.t && f.t <= e.t + rules.settle_ms).map_or_else(|| shown(e.t), |i| settled(frames, i, e.t + rules.settle_ms, rules.quiet_ms)),
            Kind::Mark | Kind::Step => shown(e.t),
        };
        add(&mut picked, i, Reason::of(e.kind));
    }
    for i in (0..frames.len()).filter(|&i| inside(i) && frames[i].share >= rules.scene_share) {
        add(&mut picked, settled(frames, i, frames[i].t + rules.settle_ms, rules.quiet_ms), Reason::Scene);
    }
    // Movement between the picks: one every `every_ms` while it lasts,
    // none just before a moment picked anyway.
    let telling: Vec<u64> = (0..frames.len()).filter(|&i| picked[i].is_some()).map(|i| frames[i].t).collect();
    let mut previous: Option<u64> = None;
    for i in 0..frames.len() {
        let f = frames[i];
        let next = telling.get(telling.partition_point(|&t| t <= f.t));
        if picked[i].is_some() {
            previous = Some(f.t);
        } else if inside(i) && f.share >= rules.min_share && previous.is_none_or(|p| f.t >= p + rules.every_ms) && next.is_none_or(|&n| n - f.t >= rules.every_ms) {
            add(&mut picked, i, Reason::Interval);
            previous = Some(f.t);
        }
    }

    let mut picks: Vec<Pick> = picked
        .into_iter()
        .enumerate()
        .filter_map(|(frame, reasons)| {
            let mut reasons = reasons?;
            reasons.sort_by(|a, b| b.cmp(a));
            reasons.dedup();
            Some(Pick { frame, reasons })
        })
        .collect();
    thin(&mut picks, frames, rules.max_frames);
    picks
}

/// From frame `i`, the last of its burst: the frames that follow it each
/// within `quiet_ms` of the one before, up to `until`.
fn settled(frames: &[Moment], mut i: usize, until: u64, quiet_ms: u64) -> usize {
    while frames.get(i + 1).is_some_and(|n| n.t <= until && n.t - frames[i].t < quiet_ms) {
        i += 1;
    }
    i
}

/// Down to `max` picks (0: as many as there are): of the least telling
/// kind, the one closest to its neighbours goes first.
fn thin(picks: &mut Vec<Pick>, frames: &[Moment], max: usize) {
    while max > 0 && picks.len() > max {
        let lowest = picks.iter().map(Pick::rank).min().expect("more than max > 0 picks");
        let gap = |k: usize| {
            let t = frames[picks[k].frame].t;
            let before = k.checked_sub(1).map_or(u64::MAX, |j| t - frames[picks[j].frame].t);
            let after = picks.get(k + 1).map_or(u64::MAX, |n| frames[n.frame].t - t);
            before.min(after)
        };
        let k = (0..picks.len()).filter(|&k| picks[k].rank() == lowest).min_by_key(|&k| gap(k)).expect("the lowest rank is someone's");
        picks.remove(k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(list: &[(u64, f64)]) -> Vec<Moment> {
        list.iter().map(|&(t, share)| Moment { t, share }).collect()
    }

    fn event(t: u64, kind: Kind) -> Event {
        Event { t, kind, label: String::new() }
    }

    fn seen(picks: &[Pick], frames: &[Moment]) -> Vec<(u64, Reason)> {
        picks.iter().map(|p| (frames[p.frame].t, p.reasons[0])).collect()
    }

    #[test]
    fn a_still_screen_is_its_first_and_last_picture() {
        let f = frames(&[(0, 1.0), (5000, 0.001), (9000, 0.0005)]);
        assert_eq!(seen(&pick(&f, &[], &Rules::default()), &f), [(0, Reason::Start), (9000, Reason::End)], "a blinking caret is not movement");
        assert!(pick(&[], &[], &Rules::default()).is_empty());
    }

    #[test]
    fn a_gesture_is_seen_once_the_screen_settles() {
        // A click at 1000: a menu fades in over a few frames, then a
        // later unrelated change.
        let f = frames(&[(0, 1.0), (1050, 0.05), (1150, 0.05), (1300, 0.05), (4000, 0.01), (6000, 0.0)]);
        let picks = pick(&f, &[event(1000, Kind::Action)], &Rules { every_ms: 10_000, ..Rules::default() });
        assert_eq!(seen(&picks, &f), [(0, Reason::Start), (1300, Reason::Action), (6000, Reason::End)]);
        // Nothing changed after it: the screen as it was.
        let still = frames(&[(0, 1.0), (8000, 0.01)]);
        assert_eq!(seen(&pick(&still, &[event(3000, Kind::Action)], &Rules::default()), &still)[0], (0, Reason::Action), "the most telling reason first");
    }

    #[test]
    fn a_new_scene_and_marks_are_picked() {
        let f = frames(&[(0, 1.0), (2000, 0.6), (2100, 0.1), (5000, 0.01), (7000, 0.0)]);
        let picks = pick(&f, &[event(5500, Kind::Mark)], &Rules { every_ms: 60_000, ..Rules::default() });
        assert_eq!(seen(&picks, &f), [(0, Reason::Start), (2100, Reason::Scene), (5000, Reason::Mark), (7000, Reason::End)]);
    }

    #[test]
    fn movement_gets_a_picture_every_so_often() {
        let f: Vec<Moment> = (0..=50).map(|i| Moment { t: i * 100, share: if i == 0 { 1.0 } else { 0.05 } }).collect();
        let picks = pick(&f, &[], &Rules::default());
        let times: Vec<u64> = picks.iter().map(|p| f[p.frame].t).collect();
        assert_eq!(times, [0, 1000, 2000, 3000, 4000, 5000]);
    }

    #[test]
    fn over_budget_the_least_telling_go_evenly() {
        let f: Vec<Moment> = (0..=100).map(|i| Moment { t: i * 100, share: if i == 0 { 1.0 } else { 0.05 } }).collect();
        let marks = [event(4550, Kind::Mark), event(4560, Kind::Action)];
        let picks = pick(&f, &marks, &Rules { every_ms: 100, quiet_ms: 0, max_frames: 6, ..Rules::default() });
        assert_eq!(picks.len(), 6);
        let reasons: Vec<Reason> = picks.iter().map(|p| p.reasons[0]).collect();
        assert!(reasons.contains(&Reason::Mark) && reasons.contains(&Reason::Action) && reasons.contains(&Reason::Start) && reasons.contains(&Reason::End), "{reasons:?}");
        let times: Vec<u64> = picks.iter().map(|p| f[p.frame].t).collect();
        assert!(times.windows(2).all(|w| w[1] > w[0]), "in time order: {times:?}");
    }

    #[test]
    fn only_the_part_asked_for() {
        let f: Vec<Moment> = (0..=100).map(|i| Moment { t: i * 100, share: if i == 0 { 1.0 } else { 0.05 } }).collect();
        let picks = pick(&f, &[event(500, Kind::Mark)], &Rules { from_ms: 3000, to_ms: 5000, ..Rules::default() });
        assert_eq!(seen(&picks, &f), [(3000, Reason::Start), (4000, Reason::Interval), (5000, Reason::End)], "a mark outside is left out");
    }
}
