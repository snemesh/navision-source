// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the computer draws, from the processor's energy meter (RAPL in
//! powercap): watts from two readings, read every few seconds only while
//! something shows them ([`Change::Metering`]). The kernel lets only root
//! read the meter; `scripts/install-power` gives it to the desktop's user.
//! Without it the part is missing.

use crate::source::{Poke, Source, Update};
use nova_system::{Change, Domain, Draw, Part};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

const POWERCAP: &str = "/sys/class/powercap";
/// How often the watts are read again while shown.
const EVERY: Duration = Duration::from_secs(2);
/// The first watts come sooner: the control centre has just opened.
const FIRST: Duration = Duration::from_secs(1);

/// One package's counter: microjoules since some moment, going round at `range`.
struct Zone {
    energy: PathBuf,
    range: u64,
}

/// A reading of every zone, and when.
struct Reading {
    at: Instant,
    energy: Vec<u64>,
}

pub struct Rapl {
    zones: Vec<Zone>,
    poke: Option<Poke>,
    /// Stops the ticker when dropped; there while measuring.
    ticker: Option<Sender<()>>,
    last: Option<Reading>,
}

impl Rapl {
    pub fn new() -> Self {
        Self { zones: zones(Path::new(POWERCAP)), poke: None, ticker: None, last: None }
    }

    fn read_zones(&self) -> Option<Vec<u64>> {
        (!self.zones.is_empty()).then_some(())?;
        self.zones.iter().map(|z| number(&z.energy)).collect()
    }

    fn start(&mut self) {
        let Some(poke) = self.poke.clone() else { return };
        if self.ticker.is_some() {
            return;
        }
        let (stop, stopped) = mpsc::channel::<()>();
        let spawned = std::thread::Builder::new().name("draw-ticker".into()).spawn(move || {
            let mut wait = FIRST;
            // Ends when the sender is dropped (metering stops, the source goes) or the service is gone.
            while matches!(stopped.recv_timeout(wait), Err(RecvTimeoutError::Timeout)) && poke.poke() {
                wait = EVERY;
            }
        });
        match spawned {
            Ok(_) => self.ticker = Some(stop),
            Err(err) => tracing::warn!(%err, "cannot start the draw ticker"),
        }
    }
}

/// The package zones (`intel-rapl:0`, `intel-rapl:1`…; AMD's too go by
/// that name), not their parts (`intel-rapl:0:0`, the cores).
fn zones(root: &Path) -> Vec<Zone> {
    let Ok(dir) = std::fs::read_dir(root) else { return Vec::new() };
    let mut zones: Vec<(String, Zone)> = dir
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().into_string().ok()?;
            let (_, index) = file.split_once(':')?;
            if index.contains(':') || !index.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let path = e.path();
            let name = std::fs::read_to_string(path.join("name")).unwrap_or_default();
            name.trim().starts_with("package").then_some(())?;
            Some((file, Zone { energy: path.join("energy_uj"), range: number(&path.join("max_energy_range_uj")).unwrap_or(u64::MAX) }))
        })
        .collect();
    zones.sort_by(|a, b| a.0.cmp(&b.0));
    zones.into_iter().map(|(_, z)| z).collect()
}

fn number(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Microjoules from `before` to `now` on a counter that goes round at `range`.
fn spent(before: u64, now: u64, range: u64) -> u64 {
    if now >= before { now - before } else { range.saturating_sub(before) + now }
}

/// Watts between two readings of the same zones.
fn watts(before: &Reading, now: &Reading, ranges: impl Iterator<Item = u64>) -> Option<u32> {
    let seconds = now.at.checked_duration_since(before.at)?.as_secs_f64();
    if seconds < 0.2 {
        return None;
    }
    let joules: u64 = before.energy.iter().zip(&now.energy).zip(ranges).map(|((b, n), r)| spent(*b, *n, r)).sum();
    Some((joules as f64 / 1e6 / seconds).round() as u32)
}

impl Source for Rapl {
    fn domain(&self) -> Domain {
        Domain::Draw
    }

    fn read(&mut self) -> Update {
        let Some(energy) = self.read_zones() else {
            self.last = None;
            return Update::Draw(Part::Missing);
        };
        if self.ticker.is_none() {
            self.last = None;
            return Update::Draw(Part::Ready(Draw { watts: None }));
        }
        let now = Reading { at: Instant::now(), energy };
        let watts = self.last.as_ref().and_then(|before| watts(before, &now, self.zones.iter().map(|z| z.range)));
        self.last = Some(now);
        Update::Draw(Part::Ready(Draw { watts }))
    }

    fn watch(&mut self, poke: Poke) {
        self.poke = Some(poke);
    }

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        let Change::Metering(on) = change else { return Err(format!("{change:?} is not the meter's")) };
        if on {
            self.start();
        } else {
            self.ticker = None;
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watts_from_two_readings_across_the_counter_going_round() {
        let at = Instant::now();
        let before = Reading { at, energy: vec![1_000_000, 900] };
        let now = Reading { at: at + Duration::from_secs(2), energy: vec![57_000_000, 100] };
        // 56 J on the first package, 200 µJ round the second's 1000.
        assert_eq!(watts(&before, &now, [u64::MAX, 1000].into_iter()), Some(28));
        let soon = Reading { at: at + Duration::from_millis(50), energy: vec![1_000_100, 901] };
        assert_eq!(watts(&before, &soon, [u64::MAX, 1000].into_iter()), None, "too close to tell");
        assert_eq!(spent(900, 100, 1000), 200);
    }

    #[test]
    fn packages_only_and_in_order() {
        let root = std::env::temp_dir().join(format!("nova-rapl-{}", std::process::id()));
        let zone = |dir: &str, name: &str| {
            let d = root.join(dir);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("name"), format!("{name}\n")).unwrap();
            std::fs::write(d.join("energy_uj"), "5\n").unwrap();
            std::fs::write(d.join("max_energy_range_uj"), "65532610987\n").unwrap();
        };
        zone("intel-rapl:1", "package-1");
        zone("intel-rapl:0", "package-0");
        zone("intel-rapl:0:0", "core");
        zone("intel-rapl:2", "psys");
        std::fs::create_dir_all(root.join("intel-rapl")).unwrap();
        let found = zones(&root);
        let _ = std::fs::remove_dir_all(&root);
        let names: Vec<_> = found.iter().map(|z| z.energy.parent().unwrap().file_name().unwrap().to_str().unwrap().to_owned()).collect();
        assert_eq!(names, ["intel-rapl:0", "intel-rapl:1"]);
        assert_eq!(found[0].range, 65_532_610_987);
    }

    #[test]
    fn measured_only_while_asked() {
        let root = std::env::temp_dir().join(format!("nova-rapl-read-{}", std::process::id()));
        let d = root.join("intel-rapl:0");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("name"), "package-0\n").unwrap();
        std::fs::write(d.join("energy_uj"), "1000\n").unwrap();
        let (jobs, inbox) = mpsc::channel();
        let mut rapl = Rapl { zones: zones(&root), poke: None, ticker: None, last: None };
        rapl.watch(Poke(jobs));
        assert_eq!(rapl.read(), Update::Draw(Part::Ready(Draw { watts: None })));
        rapl.apply(Change::Metering(true)).unwrap();
        assert!(rapl.ticker.is_some());
        assert_eq!(rapl.read(), Update::Draw(Part::Ready(Draw { watts: None })), "the first reading only starts the count");
        assert!(inbox.recv_timeout(FIRST * 3).is_ok(), "the ticker asks for the next reading");
        rapl.apply(Change::Metering(false)).unwrap();
        assert!(rapl.ticker.is_none() && rapl.last.is_some());
        assert_eq!(rapl.read(), Update::Draw(Part::Ready(Draw { watts: None })));
        assert!(rapl.last.is_none());
        let _ = std::fs::remove_dir_all(&root);
        let mut none = Rapl { zones: Vec::new(), poke: None, ticker: None, last: None };
        assert_eq!(none.read(), Update::Draw(Part::Missing), "no meter it may read");
    }
}
