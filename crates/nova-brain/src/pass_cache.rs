// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A bounded cache for what a pass over a list makes per item — a frame
//! laying out every answer of a chat, in order (#1137). An LRU or FIFO of
//! `n` entries walked in order by a pass over more than `n` items finds
//! nothing: each item drops the one the next lookup wants, and the whole
//! list is made again every frame. Here, when full, it drops only what the
//! current pass has not used, and the bound grows to twice what one pass
//! uses: a pass never makes the same item twice, and what no pass uses any
//! more goes. (The wrapping of `nova-brain-app`'s `ui/wrap.rs` was the
//! first of its kind.)
//!
//! The caller says when a pass begins ([`PassCache::next_pass`]); between
//! passes it is an ordinary map.

use std::collections::HashMap;
use std::hash::Hash;

pub struct PassCache<K, V> {
    /// The values and the pass that last used each.
    map: HashMap<K, (V, u64)>,
    pass: u64,
    /// Kept at least before dropping: the caller's bound for a small list.
    keep: usize,
    /// Twice what the last full pass used, when that is more than `keep`.
    limit: usize,
}

impl<K: Hash + Eq, V> PassCache<K, V> {
    /// Keeping at least `keep` before anything is dropped.
    pub fn new(keep: usize) -> Self {
        Self { map: HashMap::new(), pass: 0, keep, limit: 0 }
    }

    /// A new pass begins.
    pub fn next_pass(&mut self) {
        self.pass += 1;
    }

    /// The value of `key`, used by this pass.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let pass = self.pass;
        self.map.get_mut(key).map(|(v, used)| {
            *used = pass;
            &*v
        })
    }

    /// Keep `value` for `key` (in place of an older one), used by this
    /// pass; when full, what this pass has not used goes first.
    pub fn insert(&mut self, key: K, value: V) {
        if !self.map.contains_key(&key) && self.map.len() >= self.keep.max(self.limit) {
            let pass = self.pass;
            self.map.retain(|_, (_, used)| *used == pass);
            self.limit = 2 * self.map.len();
        }
        self.map.insert(key, (value, self.pass));
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl<K: Hash + Eq, V> Default for PassCache<K, V> {
    fn default() -> Self {
        Self::new(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_longer_than_the_bound_finds_all_it_made() {
        let mut c = PassCache::new(4);
        let mut made = 0;
        for _ in 0..3 {
            c.next_pass();
            for k in 0..10 {
                if c.get(&k).is_none() {
                    made += 1;
                    c.insert(k, k * 10);
                }
            }
        }
        assert_eq!(made, 10, "each once");
        assert_eq!(c.get(&7), Some(&70));
    }

    #[test]
    fn what_no_pass_uses_goes_when_full() {
        let mut c = PassCache::new(4);
        c.next_pass();
        for k in 0..4 {
            c.insert(k, ());
        }
        // A shorter list now (another chat shown): the old ones go when room is needed.
        c.next_pass();
        for k in 10..13 {
            c.insert(k, ());
        }
        assert!(c.len() <= 4 && c.get(&10).is_some() && c.get(&12).is_some(), "{}", c.len());
        assert!(c.get(&0).is_none() || c.get(&1).is_none(), "the old pass's went");
    }

    #[test]
    fn the_bound_is_kept_while_passes_are_short() {
        let mut c = PassCache::new(3);
        for k in 0..100 {
            c.next_pass();
            c.insert(k, ());
        }
        assert!(c.len() <= 3, "{}", c.len());
    }
}
