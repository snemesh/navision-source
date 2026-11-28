// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The processor's load hour by hour over the last week, for «Нагрузка за
//! неделю». Nothing samples for it: each reading leaves a mark (when, and
//! the processor's ticks since boot), and the next one spreads the average
//! load between the two marks over the hours between them, however long
//! the gap (the widget covered by windows reads nothing). A mark from an
//! earlier boot is dropped: its ticks started again from zero.
//!
//! Hours are kept by when they began (Unix hours), a slot for each hour of
//! the week; a slot left from a week before is empty again when its hour
//! comes round. The caller saves it (serde) and says which slot of the week
//! an hour is in its local time ([`Week::take`]'s `slot`).

use crate::cpu::Ticks;
use serde::{Deserialize, Serialize};

/// Hours in a week: the slots, Monday 0:00 first.
pub const SLOTS: usize = 7 * 24;
const HOUR: u64 = 3600;
/// Two readings of the same boot have boot times this close, seconds
/// (uptime is read to the second, the clock may be stepped a little).
const SAME_BOOT: u64 = 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    /// The Unix hour (seconds / 3600) it holds; 0: none yet.
    pub hour: u64,
    /// Load × seconds, and the seconds it was seen over.
    pub sum: f32,
    pub secs: f32,
}

impl Slot {
    /// Its average load, 0..=1, if it saw any of its hour.
    pub fn load(&self) -> Option<f32> {
        (self.secs > 0.0).then(|| (self.sum / self.secs).clamp(0.0, 1.0))
    }
}

/// A reading: when (Unix seconds), when the machine booted, its ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub at: u64,
    pub boot: u64,
    pub busy: u64,
    pub total: u64,
}

impl Mark {
    pub fn new(at: u64, uptime: u64, ticks: Ticks) -> Self {
        Self { at, boot: at.saturating_sub(uptime), busy: ticks.busy, total: ticks.total }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Week {
    #[serde(default)]
    pub slots: Vec<Slot>,
    #[serde(default)]
    pub last: Option<Mark>,
}

impl Default for Week {
    fn default() -> Self {
        Self { slots: vec![Slot::default(); SLOTS], last: None }
    }
}

impl Week {
    /// A new reading `m`; `slot(t)` is the slot of the week Unix time `t`
    /// falls in, local time. Whether an hour began since the last reading
    /// (time to save it).
    pub fn take(&mut self, m: Mark, slot: impl Fn(u64) -> usize) -> bool {
        if self.slots.len() != SLOTS {
            self.slots = vec![Slot::default(); SLOTS];
        }
        let before = self.last.replace(m);
        let Some(b) = before else { return false };
        let same_boot = b.boot.abs_diff(m.boot) <= SAME_BOOT;
        if !same_boot || m.at <= b.at || m.total <= b.total {
            return b.at / HOUR != m.at / HOUR;
        }
        let load = Ticks { busy: m.busy, total: m.total }.share_since(Ticks { busy: b.busy, total: b.total });
        // A gap longer than the week fills only the week.
        let mut t = b.at.max(m.at.saturating_sub(SLOTS as u64 * HOUR));
        while t < m.at {
            let end = ((t / HOUR + 1) * HOUR).min(m.at);
            let s = &mut self.slots[slot(t) % SLOTS];
            if s.hour != t / HOUR {
                *s = Slot { hour: t / HOUR, sum: 0.0, secs: 0.0 };
            }
            let secs = (end - t) as f32;
            s.sum += load * secs;
            s.secs += secs;
            t = end;
        }
        b.at / HOUR != m.at / HOUR
    }

    /// Each slot's load at `now` (Unix seconds), Monday 0:00 first: `None`
    /// for an hour not seen, or seen more than a week ago.
    pub fn loads(&self, now: u64) -> Vec<Option<f32>> {
        let current = now / HOUR;
        let oldest = current.saturating_sub(SLOTS as u64 - 1).max(1);
        (0..SLOTS).map(|i| self.slots.get(i).filter(|s| (oldest..=current).contains(&s.hour)).and_then(Slot::load)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Slots by Unix hour alone (as if local time were UTC and the week began at 0).
    fn utc(t: u64) -> usize {
        (t / HOUR) as usize % SLOTS
    }

    fn mark(at: u64, boot: u64, busy: u64, total: u64) -> Mark {
        Mark { at, boot, busy, total }
    }

    #[test]
    fn a_clock_rollback_does_not_show_future_load() {
        let mut week = Week::default();
        let before = 1000 * HOUR;
        week.take(mark(before, 0, 0, 0), utc);
        week.take(mark(before + 2 * HOUR, 0, 50, 100), utc);

        assert_eq!(week.loads(before)[utc(before)], Some(0.5));
        assert_eq!(week.loads(before)[utc(before + HOUR)], None);
    }

    #[test]
    fn a_gap_spreads_its_average_over_the_hours_it_spans() {
        let mut w = Week::default();
        let t0 = 1000 * HOUR + 1800;
        assert!(!w.take(mark(t0, 0, 0, 0), utc), "a first mark has nothing before it");
        // Two and a half hours later, the processor half busy on average.
        let hour_began = w.take(mark(t0 + 2 * HOUR + 1800, 0, 500, 1000), utc);
        assert!(hour_began);
        let loads = w.loads(t0 + 3 * HOUR);
        for h in [1000, 1001, 1002] {
            let l = loads[h as usize % SLOTS].expect("seen");
            assert!((l - 0.5).abs() < 1e-4, "{h}: {l}");
        }
        assert_eq!(w.slots[1000 % SLOTS].secs, 1800.0, "half of its first hour");
        assert_eq!(w.slots[1001 % SLOTS].secs, 3600.0);
        assert!(loads[999 % SLOTS].is_none());
    }

    #[test]
    fn readings_of_one_hour_average_by_how_long_each_lasted() {
        let mut w = Week::default();
        let t0 = 500 * HOUR;
        w.take(mark(t0, 0, 0, 0), utc);
        w.take(mark(t0 + 600, 0, 600, 600), utc);
        w.take(mark(t0 + 2400, 0, 600, 2400), utc);
        let l = w.loads(t0 + 2400)[utc(t0)].unwrap();
        assert!((l - 0.25).abs() < 1e-4, "10 min at 100 %, 30 at 0: {l}");
    }

    #[test]
    fn a_new_boot_or_a_clock_set_back_spreads_nothing() {
        let mut w = Week::default();
        let t0 = 200 * HOUR;
        w.take(mark(t0, 0, 9000, 10000), utc);
        w.take(mark(t0 + 3 * HOUR, t0 + 2 * HOUR, 10, 100), utc);
        assert!(w.loads(t0 + 3 * HOUR).iter().all(Option::is_none), "the ticks began again");
        w.take(mark(t0 + HOUR, t0 + 2 * HOUR, 20, 200), utc);
        assert!(w.loads(t0 + 3 * HOUR).iter().all(Option::is_none), "back in time");
    }

    #[test]
    fn last_weeks_hour_is_empty_until_this_weeks_comes() {
        let mut w = Week::default();
        let t0 = 3000 * HOUR;
        w.take(mark(t0, 0, 0, 0), utc);
        w.take(mark(t0 + HOUR, 0, 100, 100), utc);
        let a_week_on = t0 + SLOTS as u64 * HOUR + 10;
        assert!(w.loads(a_week_on)[utc(t0)].is_none(), "a week old");
        w.take(mark(a_week_on, 0, 100, 200), utc);
        let s = w.slots[utc(t0)];
        assert_eq!(s.hour, t0 / HOUR + SLOTS as u64, "this week's hour took the slot");
        assert!(s.secs <= 10.0, "only this week's seconds: {}", s.secs);
    }

    #[test]
    fn it_saves_and_reads_back_and_tolerates_a_short_file() {
        let mut w = Week::default();
        w.take(mark(HOUR, 0, 0, 0), utc);
        let back: Week = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        assert_eq!(back, w);
        let mut short: Week = serde_json::from_str("{}").unwrap();
        short.take(mark(HOUR, 0, 0, 0), utc);
        assert_eq!(short.slots.len(), SLOTS);
    }
}
