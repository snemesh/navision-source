// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One queue per disk: jobs on different disks run side by side, jobs on
//! the same disk one after another, so two copies never fight over one
//! drive's head (rsync and Windows' copy queue do the same; Nautilus and
//! KIO run every job at once). Jobs on one disk run in the order they were
//! started, whatever order their threads find their disks in.
//!
//! [`Lanes`] is the bookkeeping alone, no threads: which lanes run, what
//! waits in each, and the jobs still finding their disk. A job expected
//! ([`Lanes::expect`]) holds back every job started after it until it
//! [`arrive`](Lanes::arrive)s, the way a ticket number keeps a queue fair:
//! finding the disk is one `stat`, so the wait is that long, and a job
//! cancelled meanwhile stops holding anyone ([`Lanes::forget`]).
//! [`serve`] puts a started lane to work: its thread runs the job and
//! whatever queued up behind it, and ends when the lane is empty. No lane
//! thread waits for work that is not there.

use std::{
    collections::{HashMap, VecDeque},
    hash::Hash,
    sync::{Mutex, PoisonError},
};

/// Where a job goes once its disk is known.
pub(crate) enum Start<K, T> {
    /// To the lane `K`, which was idle: run it now and serve that lane.
    Lane(K, T),
    /// Nowhere: run it now (no disk to wait on, or cancelled and ending).
    Now(T),
}

/// Running lanes by key, each with the tasks waiting in it, and the order
/// jobs were started in.
pub(crate) struct Lanes<K, T> {
    lanes: HashMap<K, VecDeque<T>>,
    /// Jobs by ticket, oldest first, until they join a lane: None while
    /// its thread is still finding the disk.
    order: VecDeque<(u64, Option<(K, T)>)>,
}

impl<K: Hash + Eq + Clone, T> Default for Lanes<K, T> {
    fn default() -> Self {
        Self { lanes: HashMap::new(), order: VecDeque::new() }
    }
}

impl<K: Hash + Eq + Clone, T> Lanes<K, T> {
    /// A job with `ticket` was started (tickets grow in start order): no job
    /// started after it joins a lane before it does.
    pub fn expect(&mut self, ticket: u64) {
        self.order.push_back((ticket, None));
    }

    /// The job `ticket` knows its disk: `key`, or None when it needs none
    /// or cannot tell. `gone`: cancelled, so it ends at once instead. What
    /// may start now comes back — this job, and those started after it
    /// that only waited for it, in order.
    pub fn arrive(&mut self, ticket: u64, key: Option<K>, task: T, gone: bool) -> Vec<Start<K, T>> {
        let slot = self.order.iter().position(|(t, _)| *t == ticket);
        let (Some(at), Some(key), false) = (slot, key, gone) else {
            // Not held back by anything, and holding back no one.
            if let Some(at) = slot {
                self.order.remove(at);
            }
            let mut out = vec![Start::Now(task)];
            out.extend(self.admit());
            return out;
        };
        self.order[at].1 = Some((key, task));
        self.admit()
    }

    /// The job `ticket` was cancelled before it knew its disk: it holds
    /// back no one any more (when it arrives, it ends at once).
    pub fn forget(&mut self, ticket: u64) -> Vec<Start<K, T>> {
        self.order.retain(|(t, slot)| *t != ticket || slot.is_some());
        self.admit()
    }

    /// Move the jobs at the head of the order whose disk is known into
    /// their lanes; those finding an idle lane start.
    fn admit(&mut self) -> Vec<Start<K, T>> {
        let mut out = Vec::new();
        while self.order.front().is_some_and(|(_, slot)| slot.is_some()) {
            let Some((_, Some((key, task)))) = self.order.pop_front() else { break };
            if let Some(task) = self.submit(key.clone(), task) {
                out.push(Start::Lane(key, task));
            }
        }
        out
    }

    /// Bring `task` to the lane `key`: back to be run now when the lane was
    /// idle (it runs from now on), else None and it waits its turn.
    pub fn submit(&mut self, key: K, task: T) -> Option<T> {
        match self.lanes.get_mut(&key) {
            Some(waiting) => {
                waiting.push_back(task);
                None
            }
            None => {
                self.lanes.insert(key, VecDeque::new());
                Some(task)
            }
        }
    }

    /// The lane `key` finished a task: the next one to run, or None, and
    /// the lane is idle from now on.
    pub fn next(&mut self, key: &K) -> Option<T> {
        let next = self.lanes.get_mut(key)?.pop_front();
        if next.is_none() {
            self.lanes.remove(key);
        }
        next
    }

    /// Take the waiting tasks `which` picks out of their lanes and out of
    /// the order (cancelled before their turn); running ones are not here
    /// to take.
    pub fn take(&mut self, mut which: impl FnMut(&T) -> bool) -> Vec<T> {
        let mut out = Vec::new();
        for waiting in self.lanes.values_mut() {
            let mut kept = VecDeque::with_capacity(waiting.len());
            for t in waiting.drain(..) {
                if which(&t) {
                    out.push(t);
                } else {
                    kept.push_back(t);
                }
            }
            *waiting = kept;
        }
        let mut kept = VecDeque::with_capacity(self.order.len());
        for (ticket, slot) in self.order.drain(..) {
            match slot {
                Some((_, t)) if which(&t) => out.push(t),
                slot => kept.push_back((ticket, slot)),
            }
        }
        self.order = kept;
        out
    }

    #[cfg(test)]
    fn running(&self) -> usize {
        self.lanes.len()
    }

    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.lanes.values().map(VecDeque::len).sum::<usize>() + self.order.iter().filter(|(_, s)| s.is_some()).count()
    }
}

/// Be the lane `key` of `lanes`, which `first` just started: run (`exec`)
/// it and the tasks queued behind it, then return when the lane is empty.
pub(crate) fn serve<K: Hash + Eq + Clone, T>(lanes: &Mutex<Lanes<K, T>>, key: K, first: T, mut exec: impl FnMut(T)) {
    let mut next = first;
    loop {
        exec(next);
        match lanes.lock().unwrap_or_else(PoisonError::into_inner).next(&key) {
            Some(t) => next = t,
            None => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    /// What started: lanes with their task, and tasks run at once.
    fn started<K: std::fmt::Debug, T: std::fmt::Debug>(v: Vec<Start<K, T>>) -> Vec<String> {
        v.into_iter()
            .map(|s| match s {
                Start::Lane(k, t) => format!("{k:?}:{t:?}"),
                Start::Now(t) => format!("now:{t:?}"),
            })
            .collect()
    }

    #[test]
    fn one_runs_per_lane_and_the_rest_wait_in_order() {
        let mut l = Lanes::default();
        assert_eq!(l.submit("sda", 1), Some(1), "an idle lane runs it now");
        assert_eq!(l.submit("sda", 2), None, "the lane is busy: it waits");
        assert_eq!(l.submit("sdb", 3), Some(3), "another disk runs at once");
        assert_eq!(l.submit("sda", 4), None);
        assert_eq!(l.next(&"sda"), Some(2), "first come, first run");
        assert_eq!(l.next(&"sda"), Some(4));
        assert_eq!(l.next(&"sda"), None, "empty: the lane ends");
        assert_eq!(l.running(), 1);
        assert_eq!(l.submit("sda", 5), Some(5), "and starts again with the next job");
        assert_eq!(l.next(&"sdb"), None);
        assert_eq!(l.next(&"sda"), None);
        assert_eq!(l.running(), 0, "nothing left running");
        assert_eq!(l.next(&"sda"), None, "an unknown lane has nothing");
    }

    #[test]
    fn jobs_join_their_lanes_in_the_order_they_were_started() {
        let mut l = Lanes::default();
        for t in 1..=4 {
            l.expect(t);
        }
        // Their threads find the disk in another order.
        assert!(l.arrive(3, Some("sda"), 3, false).is_empty(), "3 waits for 1 and 2");
        assert!(l.arrive(2, Some("sdb"), 2, false).is_empty(), "even on another disk: one stat away");
        assert_eq!(started(l.arrive(1, Some("sda"), 1, false)), ["\"sda\":1", "\"sdb\":2"], "1 lets 2 through; 3 queues behind 1");
        assert_eq!(started(l.arrive(4, None, 4, false)), ["now:4"], "a job needing no disk runs at once");
        assert_eq!(l.next(&"sda"), Some(3), "then 3, after 1 on its disk");
        assert_eq!((l.next(&"sda"), l.next(&"sdb")), (None, None));
        assert_eq!(l.running(), 0);
    }

    #[test]
    fn a_job_cancelled_before_it_knows_its_disk_holds_no_one_back() {
        let mut l = Lanes::default();
        l.expect(1);
        l.expect(2);
        assert!(l.arrive(2, Some("sda"), 2, false).is_empty());
        assert_eq!(started(l.forget(1)), ["\"sda\":2"], "2 goes once 1 is cancelled");
        assert_eq!(started(l.arrive(1, Some("sda"), 1, true)), ["now:1"], "1 ends at once, never queued");
        l.expect(3);
        assert_eq!(started(l.arrive(3, Some("sda"), 3, true)), ["now:3"], "cancelled on arrival: not behind 2");
        assert_eq!(l.next(&"sda"), None);
    }

    #[test]
    fn waiting_tasks_are_taken_out_without_a_turn() {
        let mut l = Lanes::default();
        l.submit(1, "running");
        l.submit(1, "a");
        l.submit(1, "b");
        l.submit(1, "c");
        l.expect(7);
        l.expect(8);
        assert!(l.arrive(8, Some(1), "held", false).is_empty());
        assert_eq!(l.take(|t| *t == "b" || *t == "running" || *t == "held"), ["b", "held"], "only what waits, in a lane or in the order");
        assert_eq!((l.next(&1), l.next(&1), l.next(&1)), (Some("a"), Some("c"), None));
    }

    #[test]
    fn threads_finding_their_disk_in_any_order_still_run_in_start_order() {
        const N: u64 = 24;
        let lanes = Arc::new(Mutex::new(Lanes::default()));
        let ran = Arc::new(Mutex::new(Vec::new()));
        let now = Arc::new(AtomicUsize::new(0));
        for t in 0..N {
            lanes.lock().unwrap().expect(t);
        }
        let threads: Vec<_> = (0..N)
            .map(|t| {
                let (lanes, ran, now) = (lanes.clone(), ran.clone(), now.clone());
                std::thread::spawn(move || {
                    // A stat that takes longer for the early ones.
                    std::thread::sleep(std::time::Duration::from_micros((N - t) * 300));
                    let exec = |job: u64| {
                        assert_eq!(now.fetch_add(1, Ordering::SeqCst), 0, "never two on one disk");
                        ran.lock().unwrap().push(job);
                        now.fetch_sub(1, Ordering::SeqCst);
                    };
                    let starts = lanes.lock().unwrap().arrive(t, Some("sda"), t, false);
                    for s in starts {
                        match s {
                            Start::Lane(k, job) => serve(&lanes, k, job, exec),
                            Start::Now(job) => exec(job),
                        }
                    }
                })
            })
            .collect();
        for th in threads {
            th.join().unwrap();
        }
        assert_eq!(*ran.lock().unwrap(), (0..N).collect::<Vec<_>>(), "first started, first run");
        assert_eq!(lanes.lock().unwrap().running(), 0, "the lane ended with its last job");
    }
}
