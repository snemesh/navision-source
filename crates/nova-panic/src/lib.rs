// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a panic ends in a NovaOS program: the whole process, unless the
//! panicking thread is a worker ([`spawn`]), which fails only its job.
//!
//! Release builds unwind (`panic = "unwind"` in the root Cargo.toml) so that
//! a worker's `catch_unwind` can work. Everywhere else a panic must still end
//! the program at once, as `panic = "abort"` did: a thread that dies quietly
//! leaves a program running half-broken. So every binary calls [`install`]
//! (or [`install_default`]) first thing in `main`: the hook reports the
//! panic, then aborts unless the thread is a worker.

mod worker;

pub use worker::{catch, in_worker, spawn};

use std::{any::Any, panic::PanicHookInfo};

/// Report every panic with `report`, then end the process unless the
/// panicking thread is a worker.
pub fn install(report: impl Fn(&PanicHookInfo<'_>) + Send + Sync + 'static) {
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        if ends_process(in_worker()) {
            std::process::abort();
        }
    }));
}

/// [`install`] with Rust's own report (the thread, the place, the message).
pub fn install_default() {
    let std_report = std::panic::take_hook();
    install(move |info| std_report(info));
}

/// Whether a panic on this thread ends the process: everywhere but in a
/// worker, whose `catch_unwind` turns it into that job's failure.
fn ends_process(in_worker: bool) -> bool {
    !in_worker
}

/// The text of a `panic!`; other payloads (`panic_any`) have none.
pub fn message(payload: &(dyn Any + Send)) -> &str {
    if let Some(s) = payload.downcast_ref::<&str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s
    } else {
        "<non-string panic payload>"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_worker_panic_spares_the_process() {
        assert!(ends_process(false), "the main thread, or any thread not a worker, ends the process");
        assert!(!ends_process(true), "a worker's panic fails only its job");
        assert!(ends_process(in_worker()), "a test's thread is no worker");
    }

    /// Run this test binary again as a child that installs the hook and
    /// does `case`; how the child ended.
    fn child(case: &str) -> std::process::ExitStatus {
        let me = std::env::current_exe().unwrap();
        let out = std::process::Command::new(me).args(["--exact", "tests::child_case", "--nocapture"]).env("NOVA_PANIC_CASE", case).output().unwrap();
        out.status
    }

    /// Not a test of its own: what [`child`] runs (nothing without the variable).
    #[test]
    fn child_case() {
        let Ok(case) = std::env::var("NOVA_PANIC_CASE") else { return };
        install_default();
        match case.as_str() {
            "plain-thread" => {
                let _ = std::thread::spawn(|| panic!("in a plain thread")).join();
            }
            "worker" => spawn("child-worker", || panic!("in a worker")).unwrap().join().unwrap(),
            _ => unreachable!(),
        }
        std::process::exit(7);
    }

    #[test]
    fn a_panic_off_the_workers_aborts_and_a_workers_does_not() {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(child("plain-thread").signal(), Some(6), "SIGABRT: the process ends with the thread");
        assert_eq!(child("worker").code(), Some(7), "the program went on past its worker's panic");
    }

    #[test]
    fn message_of_str_and_string_payloads() {
        let s: Box<dyn Any + Send> = Box::new("index out of bounds");
        assert_eq!(message(s.as_ref()), "index out of bounds");
        let s: Box<dyn Any + Send> = Box::new(format!("bad {}", 42));
        assert_eq!(message(s.as_ref()), "bad 42");
        let s: Box<dyn Any + Send> = Box::new(7u32);
        assert_eq!(message(s.as_ref()), "<non-string panic payload>");
    }
}
