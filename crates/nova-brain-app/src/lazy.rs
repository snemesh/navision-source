// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Values made off the window's thread and kept in a small cache: asked
//! for while drawing, made by a worker thread that runs only while there is
//! something to make (`nova_app::worker`, the newest asked first: it is
//! what the user is looking at), taken in by [`Lazy::pump`] when the worker
//! wakes the window. The least recently asked go first, past a count and a
//! cost. Highlighted code blocks, SVG pictures of the transcript and the
//! thumbnails of attached pictures use it.

use nova_app::worker::{Order, Worker};
use nova_app::Waker;
use std::{
    collections::{HashSet, VecDeque},
    hash::Hash,
    sync::Arc,
};

/// How a value is made, on the worker.
pub type Make<K, V> = Arc<dyn Fn(&K) -> V + Send + Sync>;

pub struct Lazy<K, V> {
    /// Least recently asked first.
    cache: VecDeque<(K, V)>,
    asked: HashSet<K>,
    worker: Worker<K, (K, V)>,
    cost: fn(&V) -> usize,
    count: usize,
    max_cost: usize,
}

impl<K, V> Lazy<K, V>
where
    K: Hash + Eq + Clone + Send + 'static,
    V: Clone + Send + 'static,
{
    /// A cache of at most `count` values costing `max_cost` together
    /// (`cost` of each); `make` runs on the worker thread named `name`.
    pub fn new(name: &'static str, count: usize, max_cost: usize, cost: fn(&V) -> usize, make: Make<K, V>, wake: Waker) -> Self {
        let worker = Worker::new(name, Order::NewestFirst, wake, move |key: K| {
            let v = make(&key);
            (key, v)
        });
        Self { cache: VecDeque::new(), asked: HashSet::new(), worker, cost, count, max_cost }
    }

    /// The value for `key` when it is made; otherwise none, and it is
    /// asked for (once).
    pub fn get(&mut self, key: &K) -> Option<V> {
        if let Some(i) = self.cache.iter().position(|(k, _)| k == key) {
            let entry = self.cache.remove(i)?;
            let v = entry.1.clone();
            self.cache.push_back(entry);
            return Some(v);
        }
        if self.asked.insert(key.clone()) {
            self.worker.push(key.clone());
        }
        None
    }

    /// The value for `key` if it is made, without asking for it.
    pub fn peek(&self, key: &K) -> Option<&V> {
        self.cache.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Take in what the worker made since. True when something came.
    pub fn pump(&mut self) -> bool {
        let mut got = false;
        for (key, v) in self.worker.answers() {
            got = true;
            self.asked.remove(&key);
            self.cache.push_back((key, v));
        }
        if got {
            let cost = self.cost;
            let total = |c: &VecDeque<(K, V)>| c.iter().map(|(_, v)| cost(v)).sum::<usize>();
            while self.cache.len() > self.count || (self.cache.len() > 1 && total(&self.cache) > self.max_cost) {
                self.cache.pop_front();
            }
        }
        got
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.worker.busy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Its answers taken in, once the worker's jobs (counted by `wake`) are done.
    fn settle<K: Hash + Eq + Clone + Send + 'static, V: Clone + Send + 'static>(l: &mut Lazy<K, V>, wake: &nova_app::Waker) {
        nova_app::prints::rest(wake);
        l.pump();
    }

    #[test]
    fn values_come_from_the_worker_once_and_the_cache_is_bounded() {
        let made = Arc::new(AtomicUsize::new(0));
        let woken = Arc::new(AtomicUsize::new(0));
        let (m, w) = (made.clone(), woken.clone());
        let wake: nova_app::Waker = Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        let mut l: Lazy<u32, String> = Lazy::new(
            "test-lazy",
            4,
            30,
            |v: &String| v.len(),
            Arc::new(move |k| {
                m.fetch_add(1, Ordering::SeqCst);
                "x".repeat(*k as usize)
            }),
            wake.clone(),
        );
        assert_eq!(l.get(&3), None);
        assert_eq!(l.get(&3), None, "asked once");
        settle(&mut l, &wake);
        assert_eq!(l.get(&3).as_deref(), Some("xxx"));
        assert_eq!(made.load(Ordering::SeqCst), 1);
        assert!(woken.load(Ordering::SeqCst) >= 1, "the window was woken");
        assert!(!l.running(), "the worker is gone when there is nothing to do");
        for k in 1..=6 {
            l.get(&k);
            settle(&mut l, &wake);
        }
        assert!(l.len() <= 4, "by count");
        l.get(&20);
        settle(&mut l, &wake);
        assert!(l.peek(&20).is_some() && l.len() <= 2, "by cost: {}", l.len());
    }
}
