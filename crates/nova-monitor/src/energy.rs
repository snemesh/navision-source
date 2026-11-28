// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The processor's power from RAPL energy counters
//! (`/sys/class/powercap/intel-rapl:*`, AMD's too): watts between two
//! readings, the counter's wrap included. A counter only root may read
//! (the kernel's default since 2020) gives nothing; NovaOS's
//! `install-power` hands it to the user.

use crate::fs::Root;
use std::time::Instant;

/// One counter: the package or its cores.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Reading {
    uj: u64,
    /// The counter's range: past it, it starts again from 0.
    range: u64,
    at: Instant,
}

/// Watts the counters said last, and the readings to compare the next ones with.
#[derive(Debug, Default)]
pub struct Energy {
    package: Option<Reading>,
    cores: Option<Reading>,
}

/// Watts now.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Power {
    pub package: f32,
    /// The cores' part of the package; the rest is cache, memory controller and I/O.
    pub cores: Option<f32>,
}

/// Microjoules spent between two readings, over the wrap if there was one.
pub fn spent(before: u64, now: u64, range: u64) -> u64 {
    if now >= before {
        now - before
    } else {
        range.saturating_sub(before) + now
    }
}

fn watts(before: Option<Reading>, now: Reading) -> Option<f32> {
    let b = before?;
    let secs = now.at.duration_since(b.at).as_secs_f64();
    (secs > 0.05).then(|| (spent(b.uj, now.uj, now.range) as f64 / 1e6 / secs) as f32)
}

impl Energy {
    /// Read the counters at `at`; the power since the last reading, `None`
    /// on the first one or when they cannot be read.
    pub fn sample(&mut self, root: &Root, at: Instant) -> Option<Power> {
        let (package, cores) = zones(root);
        let read = |dir: &str| -> Option<Reading> {
            let uj = root.number(&format!("sys/class/powercap/{dir}/energy_uj"))?;
            let range = root.number(&format!("sys/class/powercap/{dir}/max_energy_range_uj")).unwrap_or(u64::MAX);
            Some(Reading { uj, range, at })
        };
        let p = package.as_deref().and_then(read)?;
        let c = cores.as_deref().and_then(read);
        let power = watts(self.package, p).map(|package| Power { package, cores: c.and_then(|c| watts(self.cores, c)) });
        self.package = Some(p);
        self.cores = c;
        power
    }
}

/// The package zone and its `core` subzone, by their `name` files.
fn zones(root: &Root) -> (Option<String>, Option<String>) {
    let mut package = None;
    let mut cores = None;
    for dir in root.names("sys/class/powercap") {
        if !dir.starts_with("intel-rapl:") {
            continue;
        }
        match root.line(&format!("sys/class/powercap/{dir}/name")).as_deref() {
            Some(n) if n.starts_with("package") && package.is_none() => package = Some(dir),
            Some("core") if cores.is_none() => cores = Some(dir),
            _ => {}
        }
    }
    (package, cores)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::fake::Fake;
    use std::time::Duration;

    #[test]
    fn the_counter_wraps_past_its_range() {
        assert_eq!(spent(100, 350, 1000), 250);
        assert_eq!(spent(900, 50, 1000), 150, "over the wrap");
    }

    #[test]
    fn watts_come_from_two_readings() {
        let f = Fake::new("rapl");
        f.file("sys/class/powercap/intel-rapl:0/name", "package-0\n")
            .file("sys/class/powercap/intel-rapl:0/energy_uj", "1000000\n")
            .file("sys/class/powercap/intel-rapl:0/max_energy_range_uj", "65532610987\n")
            .file("sys/class/powercap/intel-rapl:0:0/name", "core\n")
            .file("sys/class/powercap/intel-rapl:0:0/energy_uj", "500000\n");
        let root = f.root();
        let mut e = Energy::default();
        let t0 = Instant::now();
        assert_eq!(e.sample(&root, t0), None, "one reading says nothing yet");
        f.file("sys/class/powercap/intel-rapl:0/energy_uj", "61000000\n").file("sys/class/powercap/intel-rapl:0:0/energy_uj", "20500000\n");
        let p = e.sample(&root, t0 + Duration::from_secs(2)).expect("power");
        assert!((p.package - 30.0).abs() < 1e-3 && (p.cores.expect("cores") - 10.0).abs() < 1e-3, "{p:?}");
    }

    #[test]
    fn no_counters_no_power() {
        let f = Fake::new("rapl-none");
        assert_eq!(Energy::default().sample(&f.root(), Instant::now()), None);
    }
}
