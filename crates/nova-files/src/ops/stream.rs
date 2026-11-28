// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reading a big folder in batches: the start of the listing goes to the
//! window while the rest is still being read.
//!
//! The first batch leaves after [`FIRST`] entries or [`EVERY`], whichever
//! comes first; each next one waits twice as long, in entries and in time
//! (up to [`MOST`] and [`LONGEST`]), so a folder of n entries costs
//! O(log n) batches, not n / k. A folder read within the first limits
//! arrives in one piece, as before. A batch carries only its new entries,
//! sorted here, and where each goes in the folder's order ([`Part`]): the
//! window merges them in without comparing names and never sorts on the
//! frame path, and nothing read before is copied again.

use super::*;
use crate::listing::{Merger, Part};

/// Entries before the first batch leaves.
/// (Fewer in tests: a test folder this big would slow its neighbours.)
const FIRST: usize = if cfg!(test) { 200 } else { 2_000 };
/// Most entries between two batches.
const MOST: usize = 64_000;
/// Time before the first batch leaves.
const EVERY: Duration = Duration::from_millis(100);
/// Longest time between two batches.
const LONGEST: Duration = Duration::from_secs(1);

/// When the listing so far goes out. Asked once per entry read, so it never
/// needs a timer: a folder that reads nothing sends nothing.
pub(crate) struct Pacer {
    limit: usize,
    every: Duration,
    since: Instant,
    count: usize,
}

impl Pacer {
    pub fn new(now: Instant) -> Self {
        Pacer { limit: FIRST, every: EVERY, since: now, count: 0 }
    }

    /// One more entry was read at `now`: true when a batch should leave.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.count += 1;
        if self.count < self.limit && now.saturating_duration_since(self.since) < self.every {
            return false;
        }
        self.count = 0;
        self.since = now;
        self.limit = (self.limit * 2).min(MOST);
        self.every = (self.every * 2).min(LONGEST);
        true
    }
}

/// [`fn@super::list`], handing each batch to `batch` as a [`Part`] of the
/// listing; the last part is the answer. None: `alive` said nobody wants
/// the listing any more, and reading stopped there.
pub(crate) fn list_in_batches(dir: &Path, alive: &dyn Fn() -> bool, batch: &mut dyn FnMut(Part)) -> io::Result<Option<Part>> {
    let mut merger = Merger::default();
    let mut pending = Vec::new();
    let mut pacer = Pacer::new(Instant::now());
    for e in fs::read_dir(dir)? {
        match e.ok().and_then(|e| Entry::from_dir_entry(&e)) {
            Some(entry) => pending.push(entry),
            None => {
                tracing::debug!(dir = %dir.display(), "unreadable item skipped");
                continue;
            }
        }
        if pacer.tick(Instant::now()) {
            if !alive() {
                return Ok(None);
            }
            batch(merger.part(std::mem::take(&mut pending)));
        }
    }
    if !alive() {
        return Ok(None);
    }
    Ok(Some(merger.part(pending)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::Listing;

    #[test]
    fn a_small_quick_folder_is_one_piece_and_big_ones_wait_longer_each_time() {
        let t = Instant::now();
        let mut p = Pacer::new(t);
        assert!(!(1..FIRST).any(|_| p.tick(t)), "under the first limit nothing leaves");
        assert!(p.tick(t), "the first batch leaves at FIRST entries");
        assert!(!(1..FIRST * 2).any(|_| p.tick(t)) && p.tick(t), "the next one at twice that");
        let mut slow = Pacer::new(t);
        assert!(!slow.tick(t + EVERY / 2));
        assert!(slow.tick(t + EVERY), "or when the time is up, whichever comes first");
        assert!(!slow.tick(t + EVERY * 2) && slow.tick(t + EVERY * 3), "then twice as long");
    }

    #[test]
    fn a_big_folder_streams_and_ends_with_the_whole_listing() {
        let d = std::env::temp_dir().join(format!("nova-stream-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for i in 0..FIRST + 500 {
            fs::write(d.join(format!("f{i}")), "").unwrap();
        }
        let mut l = Listing::default();
        let mut batches = 0;
        let rest = list_in_batches(&d, &|| true, &mut |p| {
            assert!(p.base == l.len() && p.items.len() < FIRST + 500, "each batch has only what is new");
            assert!(l.add(p));
            batches += 1;
        });
        assert!(batches > 0, "the first entries went out before the rest");
        assert!(l.add(rest.unwrap().unwrap()));
        let names = |v: Vec<Entry>| v.into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names(l.into_entries()), names(list(&d).unwrap()), "together, the listing as list() reads it");
        assert!(list_in_batches(&d, &|| false, &mut |_| panic!("nobody wants it")).unwrap().is_none(), "a stale listing stops");
        fs::remove_dir_all(d).unwrap();
    }
}
