// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Stopping a CLI and all it started: it gets a grace period to finish on
//! its own, then its process group SIGTERM and another grace period, then
//! SIGKILL for whatever of the group is left — also when the CLI itself
//! exited in time and left a tool (an MCP server, a background command)
//! running. The CLI is reaped either way, so no zombie stays behind.

use super::lock;
use std::{
    process::Child,
    sync::Mutex,
    time::{Duration, Instant},
};

/// How often a stopping group is looked at. Only while it stops, within
/// the grace periods: a group has no descriptor to wait on (a pidfd is per
/// process), and 20 ms makes a group that ends at once cost no wait. In
/// idle nothing looks.
const LOOK: Duration = Duration::from_millis(20);

/// The CLI's exit code once its output has closed, if it exits within
/// `limit`. Looks every [`LOOK`] so that the lock stays free for [`stop_after`].
pub(super) fn wait(child: &Mutex<Child>, limit: Duration) -> Option<i32> {
    exited_within(child, limit).flatten()
}

/// `Some(code)` once the child exited within `limit` (reaped here or
/// elsewhere: then no code), `None` while it still runs.
fn exited_within(child: &Mutex<Child>, limit: Duration) -> Option<Option<i32>> {
    let start = Instant::now();
    loop {
        match lock(child).try_wait() {
            Ok(Some(status)) => return Some(status.code()),
            Ok(None) if start.elapsed() < limit => {}
            Ok(None) => return None,
            // Already reaped by the other thread.
            Err(_) => return Some(None),
        }
        std::thread::sleep(LOOK);
    }
}

/// Whether no process of `group` is left within `limit`; its leader is
/// reaped meanwhile (a zombie still counts as the group's).
fn group_gone_within(child: &Mutex<Child>, group: libc::pid_t, limit: Duration) -> bool {
    let start = Instant::now();
    loop {
        let _ = lock(child).try_wait();
        // SAFETY: signal 0 only checks that the group exists. Its id is not
        // reused while any of its processes lives.
        if unsafe { libc::kill(-group, 0) } != 0 {
            return true;
        }
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(LOOK);
    }
}

/// Stop the CLI whose input is closed, and what it started.
pub(super) fn stop_after(child: &Mutex<Child>, grace: Duration) {
    let group = lock(child).id() as libc::pid_t;
    let _ = exited_within(child, grace);
    // SAFETY: kill(2) on the CLI's own process group, made at its start.
    unsafe { libc::kill(-group, libc::SIGTERM) };
    if !group_gone_within(child, group, grace) {
        // SAFETY: as above.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let _ = lock(child).wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::process::CommandExt,
        process::{Command, Stdio},
    };

    /// Whether any process of `group` is left after a while for the
    /// killed ones to go: on a loaded machine that takes more than a moment.
    fn alive(group: libc::pid_t) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        // SAFETY: signal 0 only checks that the group exists.
        while unsafe { libc::kill(-group, 0) == 0 } {
            if Instant::now() > deadline {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn start(script: &str) -> (Mutex<Child>, libc::pid_t) {
        let child = Command::new("sh").args(["-c", script]).stdin(Stdio::null()).process_group(0).spawn().unwrap();
        let group = child.id() as libc::pid_t;
        (Mutex::new(child), group)
    }

    #[test]
    fn a_stopped_cli_takes_what_it_started_along_and_is_reaped() {
        // A CLI that ignores its closed input and leaves a tool running.
        let (child, group) = start("trap '' HUP; sleep 30 & sleep 30");
        let started = Instant::now();
        stop_after(&child, Duration::from_millis(200));
        assert!(started.elapsed() < Duration::from_secs(10), "stopped, not waited for: {:?}", started.elapsed());
        assert!(matches!(lock(&child).try_wait(), Ok(Some(_)) | Err(_)), "reaped: no zombie");
        assert!(!alive(group), "its background sleep went with it");
    }

    #[test]
    fn what_a_cli_left_behind_is_killed_even_when_it_ignores_sigterm() {
        // The CLI exits at once; its tool ignores SIGTERM and lives on.
        let (child, group) = start("(trap '' TERM; exec sleep 30) & exit 0");
        let started = Instant::now();
        stop_after(&child, Duration::from_millis(200));
        assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
        assert!(!alive(group), "the tool that ignored SIGTERM got SIGKILL");
    }

    #[test]
    fn a_cli_that_ends_in_time_is_not_waited_for_longer() {
        let (child, _) = start("exit 0");
        let started = Instant::now();
        stop_after(&child, Duration::from_secs(20));
        assert!(started.elapsed() < Duration::from_secs(10), "the group was gone: no grace waited out {:?}", started.elapsed());
    }
}
