// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How many jobs a window's threads are still at, counted by the window's
//! [`Waker`]: a [`Job`] is taken on the window's thread before the work is
//! asked for and let go by the worker once its answer is sent and the
//! window woken ([`spawn`] does both). Nothing reads the count while a
//! program runs and nothing wakes for it; a window's tests
//! (`nova_app::prints::Frames::quiet`) wait for it to reach zero instead of
//! guessing from a clock that a slow thread on a busy machine outlasts.
//!
//! The pattern is Espresso's `CountingIdlingResource` (Android UI tests):
//! up before the request goes, down after its answer, even on failure —
//! and tokio's paused clock, which does not move on while blocking work
//! runs. A crate of its own, with no dependency but `nova-panic`, so that
//! a window's model (`nova-brain`) counts its threads without knowing
//! `nova-app`.

use std::{
    cell::Cell,
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread::JoinHandle,
    time::Duration,
};

/// Wakes a window from another thread: its answers are waiting
/// (`nova_app::Waker` is this type).
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Jobs in flight, by the address of the window's waker. An entry goes
/// when its count reaches zero, so the list holds only windows whose
/// threads work right now.
static IN_FLIGHT: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
/// Told when a window's count reaches zero ([`wait_idle`]); with no one
/// waiting (a running program), telling it wakes nobody.
static AT_REST: Condvar = Condvar::new();

/// The waker's identity: every clone of it shares the address.
fn key(wake: &Waker) -> usize {
    Arc::as_ptr(wake) as *const () as usize
}

fn counts() -> MutexGuard<'static, Vec<(usize, usize)>> {
    IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner())
}

/// One job a thread works at for the window whose waker it was given.
/// Taken before the work is asked for, dropped after its last `wake()`:
/// so once the count is zero, every wake is already sent. It holds the
/// waker, so no other window's waker takes its address while it counts.
#[must_use = "the job counts only while it is held"]
pub struct Job {
    wake: Waker,
}

impl Job {
    pub fn start(wake: &Waker) -> Self {
        let key = key(wake);
        let mut counts = counts();
        match counts.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => *n += 1,
            None => counts.push((key, 1)),
        }
        Job { wake: wake.clone() }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let key = key(&self.wake);
        let mut counts = counts();
        if let Some(i) = counts.iter().position(|(k, _)| *k == key) {
            counts[i].1 -= 1;
            if counts[i].1 == 0 {
                counts.swap_remove(i);
                AT_REST.notify_all();
            }
        }
    }
}

/// Jobs the threads of the window woken by `wake` are at now.
pub fn in_flight(wake: &Waker) -> usize {
    let key = key(wake);
    counts().iter().find(|(k, _)| *k == key).map_or(0, |(_, n)| *n)
}

/// Wait, at most `limit`, until the threads of the window woken by `wake`
/// have no job in flight: whether they came to rest. For tests of a
/// window's parts that have no `Frames` (a cache over a worker).
pub fn wait_idle(wake: &Waker, limit: Duration) -> bool {
    let key = key(wake);
    let busy = |counts: &mut Vec<(usize, usize)>| counts.iter().any(|(k, _)| *k == key);
    let (counts, waited) = AT_REST.wait_timeout_while(counts(), limit, busy).unwrap_or_else(|e| e.into_inner());
    drop(counts);
    !waited.timed_out()
}

/// How long a test waits for a window's jobs ([`rest`]): far past any
/// job a test gives a thread (a picture decoded, a fake service answering)
/// in a debug build on a loaded runner, so only a thread that never answers
/// reaches it — and the test then fails saying so, instead of checking a
/// state its thread had not answered yet.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// For tests: wait until no job counted by `wake` is in flight; a job still
/// at it after [`PATIENCE`] fails the test.
pub fn rest(wake: &Waker) {
    assert!(wait_idle(wake, PATIENCE), "{} job(s) in flight after {} s: a thread never answered", in_flight(wake), PATIENCE.as_secs());
}

/// Wakes the window, then lets the job go: when the work is done, and
/// when it panicked too (the window then finds its channel closed).
struct Answered(Job);

impl Drop for Answered {
    fn drop(&mut self) {
        (self.0.wake)();
    }
}

/// Run `work` on a worker thread named `name` ([`nova_panic::spawn`]) as
/// a job of the window woken by `wake`: counted from now, and after `work`
/// (which sends its answer) the window is woken and the job let go. An
/// error when the system gives no thread; the job is gone then.
pub fn spawn(name: &str, wake: Waker, work: impl FnOnce() + Send + 'static) -> io::Result<JoinHandle<()>> {
    let answered = Answered(Job::start(&wake));
    nova_panic::spawn(name, move || {
        let answered = answered;
        work();
        drop(answered);
    })
}

/// `on` for a follower of the window woken by `wake` (a connection that
/// hears from a service for as long as it lives), counted as one job until
/// its first word: once `on` is first called, or dropped unheard (the
/// follower gave up). What the follower hears later is news, not an
/// answer, and is not waited for. A follower that keeps its connection and
/// passes nothing on to `on` (a service that does not know its request)
/// counts until the connection ends: a test's stand-in for the service
/// hangs up on followers it does not serve.
pub fn first_word<T>(wake: &Waker, on: impl Fn(T) + Send) -> impl Fn(T) + Send {
    let first = Cell::new(Some(Job::start(wake)));
    move |heard| {
        on(heard);
        first.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn jobs_count_while_held_and_by_their_window() {
        let a: Waker = Arc::new(|| {});
        let b: Waker = Arc::new(|| {});
        assert_eq!(in_flight(&a), 0);
        let one = Job::start(&a);
        let two = Job::start(&a.clone());
        assert_eq!(in_flight(&a), 2, "clones of a waker are one window");
        assert_eq!(in_flight(&b), 0, "another window's count is its own");
        drop(one);
        assert_eq!(in_flight(&a), 1);
        drop(two);
        assert_eq!(in_flight(&a), 0);
        assert!(!counts().iter().any(|(k, _)| *k == key(&a)), "no entry is kept for a window at rest");
    }

    #[test]
    fn a_spawned_job_counts_until_its_answer_is_sent_and_the_window_woken() {
        let (woke_tx, woke) = mpsc::channel();
        let wake: Waker = Arc::new(move || {
            let _ = woke_tx.send(());
        });
        let (go_tx, go) = mpsc::channel::<()>();
        let (tx, rx) = mpsc::channel();
        let thread = spawn("nova-jobs-test", wake.clone(), move || {
            let _ = go.recv();
            let _ = tx.send(42);
        })
        .unwrap();
        assert_eq!(in_flight(&wake), 1, "counted from the moment it is asked, before the thread runs");
        go_tx.send(()).unwrap();
        thread.join().unwrap();
        assert_eq!((rx.try_recv(), woke.try_recv(), in_flight(&wake)), (Ok(42), Ok(()), 0), "answered, woken, let go");
    }

    #[test]
    fn waiting_for_rest_ends_when_the_last_job_is_let_go() {
        let wake: Waker = Arc::new(|| {});
        assert!(wait_idle(&wake, Duration::ZERO), "nothing in flight: at rest at once");
        let (go_tx, go) = mpsc::channel::<()>();
        let _thread = spawn("nova-jobs-rest", wake.clone(), move || {
            let _ = go.recv();
        });
        assert!(!wait_idle(&wake, Duration::from_millis(20)), "a job in flight: not at rest");
        go_tx.send(()).unwrap();
        assert!(wait_idle(&wake, Duration::from_secs(60)), "its end is told");
    }

    #[test]
    fn a_job_that_panics_still_wakes_and_is_let_go() {
        let (woke_tx, woke) = mpsc::channel();
        let wake: Waker = Arc::new(move || {
            let _ = woke_tx.send(());
        });
        spawn("nova-jobs-panic", wake.clone(), || panic!("a bad job")).unwrap().join().unwrap();
        assert_eq!((woke.try_recv(), in_flight(&wake)), (Ok(()), 0));
    }

    #[test]
    fn a_follower_counts_until_its_first_word_or_its_end() {
        let wake: Waker = Arc::new(|| {});
        let on = first_word(&wake, |_: u32| {});
        assert_eq!(in_flight(&wake), 1, "its first word is to come");
        on(1);
        assert_eq!(in_flight(&wake), 0, "heard");
        on(2);
        assert_eq!(in_flight(&wake), 0, "news is not counted");
        let unheard = first_word(&wake, |_: u32| {});
        assert_eq!(in_flight(&wake), 1);
        drop(unheard);
        assert_eq!(in_flight(&wake), 0, "a follower that gave up unheard");
    }
}
