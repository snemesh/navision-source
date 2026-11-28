// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A cache of what frames draw (textures, shader elements), bounded twice:
//! what no frame used for a while goes, and past a limit in bytes the
//! least recently used goes first.
//!
//! Eviction runs at the end of a frame and never takes what that frame
//! used: a frame that needs more than the limit keeps all of it (and only
//! it) instead of making the same textures again and again.

use hashbrown::{Equivalent, HashMap};
use std::hash::Hash;

pub(crate) struct Lru<K, V> {
    map: HashMap<K, Slot<V>>,
    /// Sum of the entries' `bytes`.
    bytes: usize,
    limit: usize,
    /// Frames an entry may go unused before it is dropped.
    max_age: u64,
    frame: u64,
}

struct Slot<V> {
    value: V,
    bytes: usize,
    /// The frame that last used it.
    used: u64,
}

impl<K: Hash + Eq, V> Lru<K, V> {
    /// Keeps up to `limit` bytes of what frames no longer use, each for up
    /// to `max_age` frames.
    pub fn new(limit: usize, max_age: u64) -> Self {
        Self { map: HashMap::new(), bytes: 0, limit, max_age, frame: 0 }
    }

    /// The entry for `key`, marked used by this frame. Looked up by any
    /// form of the key (`&str` for a `String`), so a hit allocates nothing.
    pub fn get<Q: Hash + Equivalent<K> + ?Sized>(&mut self, key: &Q) -> Option<&mut V> {
        let frame = self.frame;
        self.map.get_mut(key).map(|s| {
            s.used = frame;
            &mut s.value
        })
    }

    /// Keep `value` for `key` (replacing what was there), costing `bytes`.
    pub fn insert(&mut self, key: K, value: V, bytes: usize) -> &mut V {
        let slot = Slot { value, bytes, used: self.frame };
        self.bytes += bytes;
        match self.map.entry(key) {
            hashbrown::hash_map::Entry::Occupied(mut e) => {
                let old = std::mem::replace(e.get_mut(), slot);
                self.bytes -= old.bytes;
                &mut e.into_mut().value
            }
            hashbrown::hash_map::Entry::Vacant(e) => &mut e.insert(slot).value,
        }
    }

    /// Call once per frame: drops what went unused too long, then the
    /// least recently used until the rest fits the limit.
    pub fn end_frame(&mut self) {
        self.end_frame_with(drop);
    }

    /// [`Self::end_frame`], handing each dropped value to `gone` (a pool
    /// that reuses its GPU memory) instead of dropping it.
    pub fn end_frame_with(&mut self, mut gone: impl FnMut(V)) {
        let last = self.frame;
        self.frame += 1;
        let (now, max_age) = (self.frame, self.max_age);
        self.drop_where(|used| now - used >= max_age, &mut gone);
        if self.bytes <= self.limit {
            return;
        }
        // Oldest first; what the last frame used stays.
        let mut older: Vec<(u64, usize)> = self.map.values().filter(|s| s.used < last).map(|s| (s.used, s.bytes)).collect();
        older.sort_unstable();
        let mut over = self.bytes - self.limit;
        for (used, bytes) in older {
            if over == 0 {
                break;
            }
            // One entry of that frame and size: those used together (a page
            // of rows) do not all go when dropping a few of them is enough.
            let mut one = true;
            for (_, slot) in self.map.extract_if(|_, s| s.used == used && s.bytes == bytes && std::mem::take(&mut one)) {
                self.bytes -= slot.bytes;
                gone(slot.value);
            }
            over = over.saturating_sub(bytes);
        }
    }

    /// Drop the entries last used in a frame `gone` picks.
    fn drop_where(&mut self, go: impl Fn(u64) -> bool, gone: &mut impl FnMut(V)) {
        for (_, slot) in self.map.extract_if(|_, s| go(s.used)) {
            self.bytes -= slot.bytes;
            gone(slot.value);
        }
    }

    /// Some entry `found` picks, not marked used (the caller keeps what it
    /// takes of it under a key of its own).
    pub fn find(&self, found: impl Fn(&V) -> bool) -> Option<&V> {
        self.map.values().map(|s| &s.value).find(|v| found(v))
    }

    /// Bytes kept now.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_no_frame_uses_ages_out() {
        let mut c: Lru<String, u32> = Lru::new(1 << 20, 3);
        c.insert("a".into(), 1, 10);
        c.insert("b".into(), 2, 10);
        for _ in 0..3 {
            assert_eq!(c.get("a"), Some(&mut 1), "looked up by &str");
            c.end_frame();
        }
        assert_eq!(c.get("b"), None, "unused for three frames");
        assert_eq!((c.len(), c.bytes()), (1, 10));
    }

    #[test]
    fn past_the_limit_the_least_recently_used_goes() {
        let mut c: Lru<u32, ()> = Lru::new(25, 1000);
        for k in 0..2 {
            c.insert(k, (), 10);
            c.end_frame();
        }
        // 0 is used again with the new one: 1 is the least recent.
        c.get(&0);
        c.insert(2, (), 10);
        c.end_frame();
        assert_eq!(c.bytes(), 20, "one went to fit 25 bytes");
        assert!(c.get(&1).is_none() && c.get(&2).is_some() && c.get(&0).is_some());
    }

    #[test]
    fn a_frame_keeps_all_it_used_even_past_the_limit() {
        let mut c: Lru<u32, ()> = Lru::new(15, 1000);
        c.insert(9, (), 10);
        c.end_frame();
        for k in 0..4 {
            c.insert(k, (), 10);
        }
        c.end_frame();
        assert_eq!(c.len(), 4, "only the older one goes");
        assert!(c.get(&9).is_none());
        // Next frame uses two of them: the other two go.
        c.get(&0);
        c.get(&1);
        c.end_frame();
        assert_eq!((c.len(), c.bytes()), (2, 20));
    }

    #[test]
    fn replacing_an_entry_counts_its_bytes_once() {
        let mut c: Lru<u32, u8> = Lru::new(100, 10);
        c.insert(1, 1, 30);
        *c.insert(1, 2, 40) += 1;
        assert_eq!((c.len(), c.bytes(), c.get(&1).copied()), (1, 40, Some(3)));
    }

    #[test]
    fn an_entry_found_by_what_it_holds_is_not_marked_used() {
        let mut c: Lru<String, u32> = Lru::new(1 << 20, 2);
        c.insert("a".into(), 7, 10);
        assert_eq!(c.find(|v| *v == 7), Some(&7));
        assert_eq!(c.find(|v| *v == 8), None);
        // Found but not used: it ages out all the same.
        for _ in 0..2 {
            c.end_frame();
            assert!(c.find(|v| *v == 7).is_some() || c.len() == 0);
        }
        assert_eq!(c.len(), 0);
    }

    /// Entries last used in the same frame do not all go when a few are enough to fit the limit (#2681).
    #[test]
    fn only_what_is_needed_to_fit_is_dropped() {
        // 25 bytes; three 10-byte entries made in one frame (a page of rows).
        let mut c: Lru<u32, ()> = Lru::new(25, 1000);
        for k in 0..3 {
            c.insert(k, (), 10);
        }
        c.end_frame();
        // The next frame draws only a new one: 40 bytes, 15 over.
        c.insert(9, (), 10);
        c.end_frame();
        assert_eq!((c.bytes(), c.len()), (20, 2), "two of the old three go, one stays with the new one");
        assert!(c.get(&9).is_some(), "what the last frame used stays");
    }
}
