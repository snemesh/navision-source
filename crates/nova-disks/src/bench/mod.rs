// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The speed test of a drive, as GNOME Disks does it: reads spread evenly
//! over the whole device, an optional write of exactly the data just read
//! back to the same place, random 4 KiB reads for the access time. The
//! result types live here; the parts are submodules: the device seam and
//! its file adapter (`dev`), aligned buffers (`buf`), the engine (`engine`),
//! when writing is allowed (`rule`), freeing a mounted drive for the write
//! test and giving it back (`free`), saved results (`store`) and the
//! threads that run it (`runner`).

mod buf;
mod dev;
mod engine;
pub mod free;
mod rule;
mod runner;
mod store;

pub use buf::AlignedBuf;
pub use dev::{BlockDev, FdDev, ALIGN};
pub use engine::run;
pub use free::{DiskOps, Free, Restored};
pub use rule::{write_test, NoWrite};
pub use runner::{Bench, BenchEvent, DevOpener, RunId, Unsupported};
pub use store::{dir as store_dir, key as store_key, load_all, save, KEEP};

use serde::{Deserialize, Serialize};

const MIB: u64 = 1 << 20;

/// What to measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    /// Read samples spread evenly over the device.
    pub samples: u32,
    /// Bytes read (and written) at each sample.
    pub sample_size: u64,
    /// Write each sample's data back where it was read.
    pub write: bool,
    /// Random 4 KiB reads for the access time.
    pub access: u32,
    /// Seeds the random offsets.
    pub seed: u64,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec { samples: 100, sample_size: 10 * MIB, write: false, access: 1000, seed: 0x9E37_79B9_7F4A_7C15 }
    }
}

/// One timed transfer: where on the device and how fast.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub offset: u64,
    /// Bytes per second.
    pub rate: f64,
}

/// One random read: where and how long it took.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Access {
    pub offset: u64,
    pub secs: f64,
}

/// The lowest, mean and highest of a series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    pub min: f64,
    pub avg: f64,
    pub max: f64,
}

impl Stats {
    pub fn of(values: impl Iterator<Item = f64>) -> Option<Stats> {
        let (mut n, mut sum, mut min, mut max) = (0usize, 0.0, f64::INFINITY, f64::NEG_INFINITY);
        for v in values {
            n += 1;
            sum += v;
            min = min.min(v);
            max = max.max(v);
        }
        (n > 0).then(|| Stats { min, avg: sum / n as f64, max })
    }
}

/// A finished (or, in progress events, partial) speed test.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BenchResult {
    /// When it ran, seconds since the epoch.
    pub when: u64,
    /// The device's size in bytes.
    pub size: u64,
    pub sample_size: u64,
    pub read: Vec<Sample>,
    #[serde(default)]
    pub write: Vec<Sample>,
    #[serde(default)]
    pub access: Vec<Access>,
    /// Reads went around the page cache (O_DIRECT); false on filesystems
    /// that refuse it (tmpfs), where rates say little.
    #[serde(default)]
    pub direct: bool,
}

impl BenchResult {
    pub fn read_stats(&self) -> Option<Stats> {
        Stats::of(self.read.iter().map(|s| s.rate))
    }

    pub fn write_stats(&self) -> Option<Stats> {
        Stats::of(self.write.iter().map(|s| s.rate))
    }

    /// The mean access time in seconds.
    pub fn access_time(&self) -> Option<f64> {
        Stats::of(self.access.iter().map(|a| a.secs)).map(|s| s.avg)
    }
}

/// Where a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Unmounting what is mounted on the drive for the write test.
    Freeing,
    /// Opening the device (the password window may be up).
    Opening,
    /// Reading (and writing back) the samples.
    Transfer,
    /// Random reads.
    Access,
    /// Mounting again what was unmounted for it.
    Restoring,
}

/// A run's progress: the phase, how much is done overall (0 to 1) and
/// what is measured so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub phase: Phase,
    pub done: f32,
    pub result: BenchResult,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_of_a_series() {
        assert_eq!(Stats::of([2.0, 4.0, 9.0].into_iter()), Some(Stats { min: 2.0, avg: 5.0, max: 9.0 }));
        assert_eq!(Stats::of(std::iter::empty()), None);
        let r = BenchResult {
            read: vec![Sample { offset: 0, rate: 1e9 }, Sample { offset: 1, rate: 3e9 }],
            access: vec![Access { offset: 0, secs: 1e-4 }, Access { offset: 4096, secs: 3e-4 }],
            ..BenchResult::default()
        };
        assert_eq!(r.read_stats().unwrap().avg, 2e9);
        assert!(r.write_stats().is_none());
        assert!((r.access_time().unwrap() - 2e-4).abs() < 1e-12);
    }

    #[test]
    fn old_results_without_new_fields_still_load() {
        let r: BenchResult = serde_json::from_str(r#"{"when":1,"size":2,"sample_size":3,"read":[{"offset":0,"rate":5.0}],"later":true}"#).unwrap();
        assert_eq!((r.read.len(), r.write.len(), r.direct), (1, 0, false));
    }
}
