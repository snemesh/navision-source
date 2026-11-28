// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Filtering and sorting a huge listing on several cores at once, so a
//! folder of a million items is searched and ordered within a frame.
//!
//! Threads are scoped to one call: started for a big slice, gone when it
//! is done; nothing waits around between calls. Small slices (most
//! folders) stay on the calling thread, where starting threads would cost
//! more than the work.

use std::{cmp::Ordering, thread};

/// Below this many items the work stays on the calling thread: filtering
/// 32 thousand names takes well under a millisecond, less than starting
/// threads (measured in `scale.rs`). Not a limit: bigger slices are split.
const ALONE: usize = 32_768;
/// At most this many threads per call. Why: the sorted pieces are merged
/// in log2(threads) passes over the whole slice, and the machine runs
/// other work (builds, agents) beside the window; at 8 a million keys sort
/// in ~20 ms, and more threads gained nothing measurable. Not a limit on
/// the work: a bigger slice gets bigger pieces.
const MOST: usize = 8;

fn threads(len: usize) -> usize {
    if len < ALONE {
        return 1;
    }
    let cores = thread::available_parallelism().map_or(1, |n| n.get());
    cores.min(MOST).min(len / (ALONE / 2)).max(1)
}

/// The items of `items` that `keep` lets through, in their order.
pub fn filter(items: &[u32], keep: impl Fn(u32) -> bool + Sync) -> Vec<u32> {
    let n = threads(items.len());
    if n == 1 {
        return items.iter().copied().filter(|&i| keep(i)).collect();
    }
    let size = items.len().div_ceil(n);
    let parts: Vec<Vec<u32>> = thread::scope(|s| {
        let keep = &keep;
        let handles: Vec<_> = items.chunks(size).map(|c| s.spawn(move || c.iter().copied().filter(|&i| keep(i)).collect::<Vec<u32>>())).collect();
        handles.into_iter().map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
    });
    let mut out = Vec::with_capacity(parts.iter().map(Vec::len).sum());
    for p in parts {
        out.extend(p);
    }
    out
}

/// `f` of every item, in their order.
pub fn map<T: Send>(items: &[u32], f: impl Fn(u32) -> T + Sync) -> Vec<T> {
    let n = threads(items.len());
    if n == 1 {
        return items.iter().map(|&i| f(i)).collect();
    }
    let size = items.len().div_ceil(n);
    let parts: Vec<Vec<T>> = thread::scope(|s| {
        let f = &f;
        let handles: Vec<_> = items.chunks(size).map(|c| s.spawn(move || c.iter().map(|&i| f(i)).collect::<Vec<T>>())).collect();
        handles.into_iter().map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
    });
    parts.into_iter().flatten().collect()
}

/// Sort `v` (no two items equal, so stability does not matter): pieces
/// sorted on their own threads, then merged two by two.
pub fn sort<T: Ord + Copy + Send + Sync>(v: &mut [T]) {
    sort_by(v, T::cmp);
}

/// [`sort`] by `cmp`, which tells no two items equal.
pub fn sort_by<T: Copy + Send + Sync>(v: &mut [T], cmp: impl Fn(&T, &T) -> Ordering + Sync) {
    let n = threads(v.len());
    if n == 1 {
        v.sort_unstable_by(&cmp);
        return;
    }
    let size = v.len().div_ceil(n);
    let cmp = &cmp;
    thread::scope(|s| {
        for c in v.chunks_mut(size) {
            s.spawn(move || c.sort_unstable_by(cmp));
        }
    });
    let mut buf = v.to_vec();
    let mut run = size;
    // Each pass merges neighbouring runs from `src` into `dst`.
    let mut in_v = true;
    while run < v.len() {
        let (src, dst): (&[T], &mut [T]) = if in_v { (&*v, &mut buf) } else { (&buf, &mut *v) };
        thread::scope(|s| {
            for (from, to) in src.chunks(run * 2).zip(dst.chunks_mut(run * 2)) {
                s.spawn(move || {
                    let (a, b) = from.split_at(run.min(from.len()));
                    merge(a, b, to, cmp);
                });
            }
        });
        in_v = !in_v;
        run *= 2;
    }
    if !in_v {
        v.copy_from_slice(&buf);
    }
}

/// Two sorted runs into `out` (as long as both).
fn merge<T: Copy>(a: &[T], b: &[T], out: &mut [T], cmp: impl Fn(&T, &T) -> Ordering) {
    let (mut i, mut j) = (0, 0);
    for slot in out.iter_mut() {
        let take_a = j == b.len() || (i < a.len() && cmp(&a[i], &b[j]) != Ordering::Greater);
        *slot = if take_a {
            i += 1;
            a[i - 1]
        } else {
            j += 1;
            b[j - 1]
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shuffled(n: u32) -> Vec<u64> {
        let mut x = 88172645463325252u64;
        (0..n)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x % 1000) << 32 | i as u64
            })
            .collect()
    }

    #[test]
    fn big_slices_sort_and_filter_as_one_thread_would() {
        for n in [0, 5, ALONE as u32 - 1, 100_003, 300_000] {
            let mut v = shuffled(n);
            let mut want = v.clone();
            want.sort_unstable();
            sort(&mut v);
            assert_eq!(v, want, "{n}");
            let mut back: Vec<u64> = shuffled(n);
            sort_by(&mut back, |a, b| b.cmp(a));
            want.reverse();
            assert_eq!(back, want, "{n} by a comparison");
            let idx: Vec<u32> = (0..n).collect();
            assert_eq!(filter(&idx, |i| i % 3 == 0), idx.iter().copied().filter(|i| i % 3 == 0).collect::<Vec<_>>());
            assert_eq!(map(&idx, |i| i * 2), idx.iter().map(|i| i * 2).collect::<Vec<_>>());
        }
    }
}
