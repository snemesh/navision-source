// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window shows: the latest reading, the journal, and the last
//! minutes of what the charts draw. Each kept series is a ring of fixed
//! length ([`History`]): a window left open for days holds the same.

use nova_monitor::journal::Journal;
use nova_monitor::{History, Snapshot};
use std::collections::HashMap;
use std::time::Instant;

/// Samples a chart of the last minute holds (one a second).
pub const MINUTE: usize = 60;
/// The load chart's two minutes.
pub const LONG: usize = 120;
/// How far a new reading of the graphics processor moves the shown one.
/// amdgpu's `gpu_busy_percent` is an instant: read once a second it jumps
/// 0 ↔ 100 % under a game or a video; easing it this much shows the load
/// of the last few seconds, as the processor's ticks do by themselves.
pub const GPU_EASE: f32 = 0.35;

#[derive(Debug)]
pub struct Feed {
    pub snap: Option<Snapshot>,
    pub cpu: History,
    /// The graphics processor's share busy, smoothed ([`GPU_EASE`]).
    pub gpu: History,
    pub gpu_busy: Option<f32>,
    /// The processor's temperature, °C.
    pub temp: History,
    pub power: History,
    /// Memory in use, a share of all of it.
    pub memory: History,
    /// The main network link, bytes a second each way.
    pub down: History,
    pub up: History,
    /// Each program's share of the processor, by group key.
    pub groups: HashMap<String, History>,
    pub journal: Option<Journal>,
    /// When the journal was read last, and why it could not be.
    pub journal_at: Option<Instant>,
    pub journal_error: Option<String>,
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            snap: None,
            cpu: History::new(LONG),
            gpu: History::new(LONG),
            gpu_busy: None,
            temp: History::new(LONG),
            power: History::new(MINUTE),
            memory: History::new(MINUTE),
            down: History::new(MINUTE),
            up: History::new(MINUTE),
            groups: HashMap::new(),
            journal: None,
            journal_at: None,
            journal_error: None,
        }
    }
}

impl Feed {
    /// A new reading: it is shown, and the charts move on by one.
    pub fn take(&mut self, s: Snapshot) {
        self.cpu.push(s.cpu);
        let busy = s.gpu.as_ref().and_then(|g| g.busy);
        self.gpu_busy = busy.map(|b| self.gpu_busy.map_or(b, |was| was + (b - was) * GPU_EASE));
        self.gpu.push(self.gpu_busy.unwrap_or(0.0));
        if let Some(t) = s.sensors.cpu() {
            self.temp.push(t.celsius);
        }
        if let Some(p) = s.power {
            self.power.push(p.package);
        }
        let m = &s.memory;
        self.memory.push(if m.total > 0 { m.used as f32 / m.total as f32 } else { 0.0 });
        if let Some(l) = s.links.iter().find(|l| l.main).or(s.links.first()) {
            self.down.push(l.down as f32);
            self.up.push(l.up_rate as f32);
        }
        // Programs that went away take their history with them.
        self.groups.retain(|key, _| s.procs.groups.iter().any(|g| &g.key == key));
        for g in &s.procs.groups {
            self.groups.entry(g.key.clone()).or_insert_with(|| History::new(MINUTE)).push(g.cpu);
        }
        self.snap = Some(s);
    }

    pub fn journal(&mut self, read: Result<Journal, String>, at: Instant) {
        match read {
            Ok(j) => {
                self.journal = Some(j);
                self.journal_error = None;
            }
            Err(why) => self.journal_error = Some(why),
        }
        self.journal_at = Some(at);
    }

    /// The highest power of the last minute.
    pub fn peak_power(&self) -> Option<f32> {
        (!self.power.is_empty()).then(|| self.power.max())
    }

    /// A program's share of the processor over the last minute, on average.
    pub fn minute_cpu(&self, key: &str) -> f32 {
        self.groups.get(key).filter(|h| !h.is_empty()).map_or(0.0, |h| h.values().sum::<f32>() / h.len() as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_monitor::procs::{Group, Kind, Restart, Table};

    fn group(key: &str, cpu: f32) -> Group {
        Group {
            key: key.into(),
            name: key.into(),
            kind: Kind::App,
            unit: String::new(),
            starter: String::new(),
            cwd: None,
            procs: Vec::new(),
            head: 0,
            restart: Restart::No,
            own: true,
            cpu,
            rss: 0,
            read: 0.0,
            write: 0.0,
            threads: 1,
        }
    }

    #[test]
    fn programs_that_went_away_forget_their_history() {
        let mut f = Feed::default();
        let snap = |groups| Snapshot { procs: Table { groups, count: 2, threads: 2 }, ..Default::default() };
        f.take(snap(vec![group("a", 0.2), group("b", 0.4)]));
        f.take(snap(vec![group("a", 0.4)]));
        assert!((f.minute_cpu("a") - 0.3).abs() < 1e-6);
        assert!(!f.groups.contains_key("b"), "b is gone");
        assert_eq!(f.cpu.len(), 2);
        assert_eq!(f.peak_power(), None, "no counters, no peak");
    }
}
