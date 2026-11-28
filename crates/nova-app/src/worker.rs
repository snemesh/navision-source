// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A worker thread that exists only while it has work, for an app's
//! blocking jobs (disk, decoding, highlighting): the first job starts it,
//! it ends when none is left, and each answer comes back through a channel
//! with the window's loop woken ([`Waker`]). Which waiting job goes next is
//! the [`Order`]: in turn, the newest first, or only the latest.

use crate::Waker;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// Which waiting job the worker takes next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Every job, in the order pushed (writing files).
    InTurn,
    /// Every job, the newest first: it is what the user looks at now
    /// (pictures and code blocks of a scrolled transcript).
    NewestFirst,
    /// Only the latest: a new job drops those that did not start yet
    /// (highlighting text that has changed since is wasted).
    Latest,
}

struct Queue<J> {
    jobs: VecDeque<J>,
    running: bool,
}

pub struct Worker<J, R> {
    queue: Arc<Mutex<Queue<J>>>,
    run: Arc<dyn Fn(J) -> R + Send + Sync>,
    tx: Sender<R>,
    rx: Receiver<R>,
    wake: Waker,
    name: &'static str,
    order: Order,
}

impl<J: Send + 'static, R: Send + 'static> Worker<J, R> {
    /// A worker whose thread is named `name` and runs `run` on each job.
    pub fn new(name: &'static str, order: Order, wake: Waker, run: impl Fn(J) -> R + Send + Sync + 'static) -> Self {
        let (tx, rx) = channel();
        Self { queue: Arc::new(Mutex::new(Queue { jobs: VecDeque::new(), running: false })), run: Arc::new(run), tx, rx, wake, name, order }
    }

    /// Queue `job`, starting the thread if none runs.
    pub fn push(&self, job: J) {
        let mut q = lock(&self.queue);
        if self.order == Order::Latest {
            q.jobs.clear();
        }
        q.jobs.push_back(job);
        if q.running {
            return;
        }
        q.running = true;
        drop(q);
        let (queue, run, tx, wake, order) = (self.queue.clone(), self.run.clone(), self.tx.clone(), self.wake.clone(), self.order);
        // Counted until its last answer has woken the window ([`crate::jobs`]).
        let job = crate::jobs::Job::start(&self.wake);
        let spawned = std::thread::Builder::new().name(self.name.into()).spawn(move || {
            drain(&queue, order, &*run, &tx, &wake);
            drop(job);
        });
        if let Err(err) = spawned {
            // No thread: the work is done here, late but not lost.
            tracing::warn!(%err, worker = self.name, "no worker thread; working on the window's thread");
            drain(&self.queue, self.order, &*self.run, &self.tx, &self.wake);
        }
    }

    /// Answers that came since last asked.
    pub fn answers(&self) -> Vec<R> {
        self.rx.try_iter().collect()
    }

    /// A job waits or runs.
    pub fn busy(&self) -> bool {
        lock(&self.queue).running
    }
}

fn lock<J>(queue: &Mutex<Queue<J>>) -> std::sync::MutexGuard<'_, Queue<J>> {
    queue.lock().unwrap_or_else(|e| e.into_inner())
}

/// Run jobs until none is left; the flag goes down under the same lock
/// that found the queue empty, so a job pushed after it starts a thread.
fn drain<J, R>(queue: &Mutex<Queue<J>>, order: Order, run: &(dyn Fn(J) -> R + Send + Sync), tx: &Sender<R>, wake: &Waker) {
    loop {
        let job = {
            let mut q = lock(queue);
            let next = if order == Order::NewestFirst { q.jobs.pop_back() } else { q.jobs.pop_front() };
            match next {
                Some(j) => j,
                None => {
                    q.running = false;
                    return;
                }
            }
        };
        let _ = tx.send(run(job));
        wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn wait(w: &Worker<u32, u32>, n: usize) -> Vec<u32> {
        let until = Instant::now() + Duration::from_secs(5);
        let mut got = Vec::new();
        while got.len() < n || w.busy() {
            got.extend(w.answers());
            assert!(Instant::now() < until, "answers: {got:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
        got.extend(w.answers());
        got
    }

    /// A worker whose jobs wait at a gate held by the test.
    fn gated(order: Order) -> (Worker<u32, u32>, Arc<Mutex<()>>) {
        let gate = Arc::new(Mutex::new(()));
        let g = gate.clone();
        let w = Worker::new("t", order, Arc::new(|| {}), move |n: u32| {
            drop(g.lock().unwrap());
            n
        });
        (w, gate)
    }

    #[test]
    fn jobs_run_in_order_and_the_thread_ends_when_done() {
        let woken = Arc::new(AtomicUsize::new(0));
        let w2 = woken.clone();
        let w = Worker::new(
            "t",
            Order::InTurn,
            Arc::new(move || {
                w2.fetch_add(1, Ordering::SeqCst);
            }),
            |n: u32| n * 10,
        );
        for n in 1..=5 {
            w.push(n);
        }
        assert_eq!(wait(&w, 5), [10, 20, 30, 40, 50]);
        assert_eq!(woken.load(Ordering::SeqCst), 5);
        assert!(!w.busy(), "no thread is left");
        w.push(6);
        assert_eq!(wait(&w, 1), [60], "a new job starts a new thread");
    }

    #[test]
    fn the_latest_job_replaces_those_waiting() {
        let (w, gate) = gated(Order::Latest);
        let held = gate.lock().unwrap();
        w.push(1);
        std::thread::sleep(Duration::from_millis(20));
        w.push(2);
        w.push(3);
        drop(held);
        assert_eq!(wait(&w, 2), [1, 3], "2 never ran");
    }

    #[test]
    fn the_newest_job_goes_first_and_none_is_dropped() {
        let (w, gate) = gated(Order::NewestFirst);
        let held = gate.lock().unwrap();
        w.push(1);
        std::thread::sleep(Duration::from_millis(20));
        w.push(2);
        w.push(3);
        drop(held);
        assert_eq!(wait(&w, 3), [1, 3, 2]);
    }
}
