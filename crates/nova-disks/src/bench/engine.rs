// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The speed test itself, generic over a [`BlockDev`]: samples read evenly
//! over the device, each written back unchanged right after its read when
//! asked, then random aligned 4 KiB reads for the access time. Blocks; the
//! caller runs it on a thread of its own, sees progress and may cancel
//! between transfers.

use super::{Access, AlignedBuf, BenchResult, BlockDev, Phase, Progress, Sample, Spec, ALIGN};
use crate::op::OpError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// One random read's size.
const ACCESS: usize = 4096;
/// Of the whole run, how much the transfers weigh against the random reads.
const TRANSFER_SHARE: f32 = 0.8;
/// Progress during random reads is told this many times.
const ACCESS_REPORTS: u32 = 25;

fn align_down(x: u64) -> u64 {
    x / ALIGN as u64 * ALIGN as u64
}

/// Where sample `i` of `n`, `len` bytes long, starts on a device of `size`
/// bytes: evenly from the start to the end, aligned.
pub(crate) fn sample_offset(i: u32, n: u32, len: u64, size: u64) -> u64 {
    let span = size.saturating_sub(len);
    if n <= 1 {
        return 0;
    }
    align_down((span as u128 * i as u128 / (n - 1) as u128) as u64)
}

/// xorshift64*: random offsets without a dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0.max(1);
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

fn rate(bytes: u64, took: Duration) -> f64 {
    bytes as f64 / took.as_secs_f64().max(1e-9)
}

fn io(what: &str, offset: u64, e: std::io::Error) -> OpError {
    OpError::Failed(format!("{what} at {offset}: {e}"))
}

/// Runs the test `spec` describes on `dev`. `progress` hears after every
/// sample and now and then during random reads; `cancel` stops it between
/// transfers with [`OpError::Cancelled`]. With `spec.write`, every byte
/// written is one just read from the same place: the device ends as it was.
pub fn run(dev: &mut dyn BlockDev, spec: &Spec, cancel: &AtomicBool, progress: &mut dyn FnMut(&Progress)) -> Result<BenchResult, OpError> {
    let size = dev.size();
    let len = align_down(spec.sample_size.min(size));
    if len == 0 || size < ACCESS as u64 {
        return Err(OpError::Invalid(format!("a device of {size} bytes is too small to measure")));
    }
    let mut result = BenchResult { size, sample_size: len, direct: dev.direct(), ..BenchResult::default() };
    let mut buf = AlignedBuf::new(len as usize, ALIGN).ok_or_else(|| OpError::Failed("no memory for the buffer".into()))?;
    let stopped = || cancel.load(Ordering::Relaxed);
    let n = spec.samples.max(1);
    for i in 0..n {
        if stopped() {
            return Err(OpError::Cancelled);
        }
        let at = sample_offset(i, n, len, size);
        let t0 = dev.now();
        dev.read_at(&mut buf, at).map_err(|e| io("read", at, e))?;
        result.read.push(Sample { offset: at, rate: rate(len, dev.now().saturating_sub(t0)) });
        if spec.write && !stopped() {
            // Exactly the bytes just read, to the same place.
            let t0 = dev.now();
            dev.write_at(&buf, at).map_err(|e| io("write", at, e))?;
            result.write.push(Sample { offset: at, rate: rate(len, dev.now().saturating_sub(t0)) });
        }
        let done = TRANSFER_SHARE * (i + 1) as f32 / n as f32;
        progress(&Progress { phase: Phase::Transfer, done, result: result.clone() });
    }
    let mut rng = Rng(spec.seed);
    let slots = (size / ACCESS as u64).max(1);
    let m = spec.access;
    let every = (m / ACCESS_REPORTS).max(1);
    for j in 0..m {
        if stopped() {
            return Err(OpError::Cancelled);
        }
        let at = rng.next() % slots * ACCESS as u64;
        let t0 = dev.now();
        dev.read_at(&mut buf[..ACCESS], at).map_err(|e| io("read", at, e))?;
        result.access.push(Access { offset: at, secs: dev.now().saturating_sub(t0).as_secs_f64() });
        if (j + 1) % every == 0 || j + 1 == m {
            let done = TRANSFER_SHARE + (1.0 - TRANSFER_SHARE) * (j + 1) as f32 / m as f32;
            progress(&Progress { phase: Phase::Access, done, result: result.clone() });
        }
    }
    result.when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::FdDev;
    use std::path::PathBuf;

    const MIB: u64 = 1 << 20;

    /// A file of `size` bytes with a pattern no two samples share, in the
    /// temp folder (tmpfs here: no O_DIRECT).
    fn image(name: &str, size: usize) -> (PathBuf, Vec<u8>) {
        image_in(&std::env::temp_dir(), name, size)
    }

    fn image_in(base: &std::path::Path, name: &str, size: usize) -> (PathBuf, Vec<u8>) {
        let dir = base.join(format!("nova-bench-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("disk.img");
        let data: Vec<u8> = (0..size).map(|i| ((i * 7 + i / 4093) % 253) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        (path, data)
    }

    fn spec(write: bool) -> Spec {
        Spec { samples: 10, sample_size: MIB, write, access: 50, seed: 7 }
    }

    #[test]
    fn samples_spread_from_start_to_end() {
        let size = 100 * MIB + 12_345;
        let offs: Vec<u64> = (0..5).map(|i| sample_offset(i, 5, 10 * MIB, size)).collect();
        assert_eq!(offs[0], 0);
        assert!(offs.iter().all(|o| o % ALIGN as u64 == 0));
        assert!(offs.windows(2).all(|w| w[0] < w[1]));
        assert!(offs[4] + 10 * MIB <= size && size - (offs[4] + 10 * MIB) < ALIGN as u64);
        assert_eq!(sample_offset(0, 1, MIB, size), 0);
    }

    #[test]
    fn reads_a_file_with_progress() {
        let (path, _) = image("read", 8 * MIB as usize);
        let mut dev = FdDev::open(&path, false).unwrap();
        let mut seen = Vec::new();
        let r = run(&mut dev, &spec(false), &AtomicBool::new(false), &mut |p| seen.push((p.phase, p.done, p.result.read.len()))).unwrap();
        assert_eq!(r.read.len(), 10);
        assert!(r.write.is_empty());
        assert_eq!(r.access.len(), 50);
        assert!(r.read.iter().all(|s| s.rate > 0.0 && s.offset + MIB <= 8 * MIB));
        assert!(r.access.iter().all(|a| a.offset % 4096 == 0 && a.offset < 8 * MIB));
        assert!(r.when > 0 && r.size == 8 * MIB && r.sample_size == MIB);
        // Progress grows to the end, through both phases.
        assert!(seen.windows(2).all(|w| w[0].1 <= w[1].1));
        assert_eq!(seen.first().map(|s| (s.0, s.2)), Some((Phase::Transfer, 1)));
        assert_eq!(seen.last().map(|s| (s.0, s.1)), Some((Phase::Access, 1.0)));
        // tmpfs refuses O_DIRECT: the result says reads were buffered.
        assert_eq!(r.direct, dev.direct());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_write_test_leaves_the_file_as_it_was() {
        let (path, data) = image("write", 6 * MIB as usize + 8192);
        let mut dev = FdDev::open(&path, true).unwrap();
        let r = run(&mut dev, &spec(true), &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(r.write.len(), 10);
        assert_eq!(r.write.iter().map(|s| s.offset).collect::<Vec<_>>(), r.read.iter().map(|s| s.offset).collect::<Vec<_>>());
        drop(dev);
        assert!(std::fs::read(&path).unwrap() == data, "every byte is back");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn direct_io_on_a_disk_filesystem_writes_back_too() {
        // The build folder lies on a real disk (ext4 on the server), where
        // O_DIRECT works and aligned buffers matter.
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        let (path, data) = image_in(&base, "direct", 4 * MIB as usize);
        let mut dev = FdDev::open(&path, true).unwrap();
        let r = run(&mut dev, &spec(true), &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(r.direct, dev.direct());
        assert_eq!((r.read.len(), r.write.len()), (10, 10));
        drop(dev);
        assert!(std::fs::read(&path).unwrap() == data);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn cancel_stops_between_transfers() {
        let (path, data) = image("cancel", 4 * MIB as usize);
        let mut dev = FdDev::open(&path, true).unwrap();
        let cancel = AtomicBool::new(false);
        let mut n = 0;
        let r = run(&mut dev, &spec(true), &cancel, &mut |_| {
            n += 1;
            if n == 3 {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!(r, Err(OpError::Cancelled));
        assert_eq!(n, 3);
        drop(dev);
        assert!(std::fs::read(&path).unwrap() == data);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn tiny_devices_and_errors() {
        let (path, _) = image("tiny", 1024);
        let mut dev = FdDev::open(&path, false).unwrap();
        assert!(matches!(run(&mut dev, &spec(false), &AtomicBool::new(false), &mut |_| {}), Err(OpError::Invalid(_))));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        // A sample larger than the device shrinks to it.
        let (path, _) = image("small", 3 * 4096 + 100);
        let mut dev = FdDev::open(&path, false).unwrap();
        let r = run(&mut dev, &Spec { samples: 3, sample_size: MIB, write: false, access: 3, seed: 1 }, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!((r.sample_size, r.read.len()), (3 * 4096, 3));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
