// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Memory: what programs hold, what the file cache holds, what is free to
//! take, and swap (`/proc/meminfo`), and how often tasks wait for memory
//! (`/proc/pressure/memory`).

use crate::fs::Root;

/// Bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Memory {
    pub total: u64,
    /// What programs hold: all that the kernel could not hand out at once.
    pub used: u64,
    /// The file cache and buffers: given back when a program needs it.
    pub cache: u64,
    pub available: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    /// Share of the last 10 s some task waited for memory, 0..=1.
    pub pressure: f32,
}

pub fn parse(text: &str) -> Memory {
    let kb = |key: &str| -> u64 {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(':')?.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };
    let total = kb("MemTotal");
    let available = kb("MemAvailable");
    let cache = (kb("Cached") + kb("Buffers") + kb("SReclaimable")).saturating_sub(kb("Shmem"));
    let swap_total = kb("SwapTotal");
    Memory { total, used: total.saturating_sub(available), cache, available, swap_total, swap_used: swap_total.saturating_sub(kb("SwapFree")), pressure: 0.0 }
}

/// `some avg10=0.31 …`: the share of the last 10 s.
pub fn parse_pressure(text: &str) -> f32 {
    text.lines()
        .find(|l| l.starts_with("some"))
        .and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("avg10=")?.parse::<f32>().ok()))
        .map_or(0.0, |pct| pct / 100.0)
}

pub fn read(root: &Root) -> Option<Memory> {
    let mut m = parse(&root.text("proc/meminfo")?);
    m.pressure = root.text("proc/pressure/memory").map_or(0.0, |t| parse_pressure(&t));
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMINFO: &str = "MemTotal:       62357228 kB\nMemFree:         1000000 kB\nMemAvailable:   51767008 kB\nBuffers:          100000 kB\nCached:         33043696 kB\nSwapTotal:       8388604 kB\nSwapFree:        7317168 kB\nShmem:            512632 kB\nSReclaimable:    1000000 kB\n";

    #[test]
    fn used_is_what_cannot_be_handed_out() {
        let m = parse(MEMINFO);
        assert_eq!(m.total, 62357228 * 1024);
        assert_eq!(m.used, (62357228 - 51767008) * 1024);
        assert_eq!(m.cache, (33043696 + 100000 + 1000000 - 512632) * 1024, "shared memory is not cache that comes back");
        assert_eq!(m.swap_used, (8388604 - 7317168) * 1024);
    }

    #[test]
    fn pressure_reads_the_ten_second_share() {
        let p = parse_pressure("some avg10=4.66 avg60=1.00 avg300=0.50 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n");
        assert!((p - 0.0466).abs() < 1e-6);
        assert_eq!(parse_pressure(""), 0.0);
    }
}
