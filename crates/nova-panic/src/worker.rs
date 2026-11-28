// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Worker threads: each one named, and a panic in one is the failure of
//! its job, never of the program.
//!
//! [`spawn`] runs the body under `catch_unwind`. The panic hook
//! ([`crate::install`]) has already reported the panic and, seeing a
//! worker, let it unwind; here it is logged once more as that job's
//! failure, with the thread's name, and the thread ends. What the job owned
//! is dropped while it unwinds, so a requester waiting on a channel sees it
//! close (or gets the error reply a drop guard sends) instead of waiting
//! forever.

use std::{
    cell::Cell,
    io::{self, Write},
    panic::{catch_unwind, AssertUnwindSafe},
    thread::JoinHandle,
};

thread_local! {
    /// This thread was started by [`spawn`]: its panic is caught.
    static IN_WORKER: Cell<bool> = const { Cell::new(false) };
}

/// Start `work` on a worker thread named `name`; an error when the system
/// gives no thread. A panic in `work` is logged and ends only this thread.
pub fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<JoinHandle<()>> {
    let owned = name.to_owned();
    std::thread::Builder::new().name(owned.clone()).spawn(move || {
        if let Err(name) = run(&owned, work) {
            // Straight to stderr (the program's log): logging may be what panicked.
            let _ = writeln!(io::stderr(), "PANIC: worker thread '{name}' panicked: its job failed, the program goes on");
        }
    })
}

/// Run `work` as a worker; `Err` (with the thread's name) when it panicked.
fn run(name: &str, work: impl FnOnce()) -> Result<(), String> {
    IN_WORKER.with(|w| w.set(true));
    // Unwind safety: what a job shares with other threads goes through
    // channels and locks (taken with `into_inner` past a poisoning), and its
    // own state is dropped with it.
    catch_unwind(AssertUnwindSafe(work)).map_err(|_| name.to_owned())
}

/// Run one job on the current thread as a worker would: a panic in it is
/// that job's failure (`None`), not the program's. For a thread that serves
/// many jobs and must outlive a bad one (an MCP tool call).
pub fn catch<T>(work: impl FnOnce() -> T) -> Option<T> {
    let was = IN_WORKER.with(|w| w.replace(true));
    let result = catch_unwind(AssertUnwindSafe(work)).ok();
    IN_WORKER.with(|w| w.set(was));
    result
}

/// Whether the current thread is a worker ([`spawn`]).
pub fn in_worker() -> bool {
    IN_WORKER.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_panicking_worker_is_reported_and_the_process_goes_on() {
        let (tx, rx) = mpsc::channel::<u32>();
        let handle = spawn("test-panics", move || {
            let _keep = tx;
            panic!("boom in a worker");
        })
        .unwrap();
        // The thread ends normally: the panic did not cross `spawn`.
        assert!(handle.join().is_ok(), "the panic is caught inside the worker");
        // What it held is dropped, so a requester is not left waiting.
        assert_eq!(rx.recv(), Err(mpsc::RecvError));
    }

    #[test]
    fn run_names_the_thread_that_panicked() {
        let caught = std::thread::spawn(|| run("test-named", || panic!("x"))).join().unwrap();
        assert_eq!(caught, Err("test-named".to_owned()));
        let fine = std::thread::spawn(|| run("test-fine", || {})).join().unwrap();
        assert_eq!(fine, Ok(()));
    }

    #[test]
    fn only_spawned_threads_are_workers() {
        assert!(!in_worker(), "the test's own thread is not a worker");
        let (tx, rx) = mpsc::channel();
        spawn("test-worker", move || tx.send(in_worker()).unwrap()).unwrap().join().unwrap();
        assert_eq!(rx.recv(), Ok(true));
        assert!(!std::thread::spawn(in_worker).join().unwrap(), "a plain thread is not");
    }

    #[test]
    fn catch_fails_only_the_job_and_restores_the_thread() {
        assert!(!in_worker());
        assert_eq!(catch(|| -> u32 { panic!("bad job") }), None);
        assert!(!in_worker(), "the thread is a plain one again");
        assert_eq!(catch(in_worker), Some(true));
    }

    #[test]
    fn a_worker_runs_its_job() {
        let (tx, rx) = mpsc::channel();
        spawn("test-job", move || tx.send(7).unwrap()).unwrap();
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok(7));
    }
}
