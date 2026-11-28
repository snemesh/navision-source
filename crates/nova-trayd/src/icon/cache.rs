// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A map with a limit: past it the oldest entry goes. For lookups that
//! are worth remembering but must not grow without end.

use std::{
    collections::{HashMap, VecDeque},
    hash::Hash,
};

pub struct Bounded<K, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
    limit: usize,
}

impl<K: Clone + Eq + Hash, V> Bounded<K, V> {
    pub fn new(limit: usize) -> Self {
        Self { map: HashMap::new(), order: VecDeque::new(), limit: limit.max(1) }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key)
    }

    /// Keeps `value`, letting the oldest entries go past the limit.
    pub fn insert(&mut self, key: K, value: V) -> &V {
        if self.map.insert(key.clone(), value).is_none() {
            self.order.push_back(key.clone());
            while self.order.len() > self.limit {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
        }
        &self.map[&key]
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
    fn the_oldest_goes_first() {
        let mut cache = Bounded::new(2);
        cache.insert("a", 1);
        cache.insert("b", 2);
        cache.insert("a", 10);
        assert_eq!((cache.len(), cache.get(&"a")), (2, Some(&10)), "a new value for a key is no new entry");
        cache.insert("c", 3);
        assert_eq!((cache.get(&"a"), cache.get(&"b"), cache.get(&"c")), (None, Some(&2), Some(&3)));
    }
}
