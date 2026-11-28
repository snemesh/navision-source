// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Processes the tools had the compositor start and may have to end — a
//! «Стенд», a test browser: found by their command line, and ended politely
//! (SIGTERM, time to close) before for sure (SIGKILL). Waiting for an exit
//! sleeps on a pidfd ([`crate::tools::web::watch::exited`]), nothing polls.

use crate::tools::web::watch::exited;
use std::{fs, time::Duration};

/// How long a process that got SIGKILL may take to go.
const KILL_WAIT: Duration = Duration::from_secs(5);

/// Processes of this user whose command line has `args` one after another.
pub fn with_args(args: &[&str]) -> Vec<u32> {
    let Ok(procs) = fs::read_dir("/proc") else { return Vec::new() };
    let me = std::process::id();
    procs
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|&pid| pid != me && runs_with(pid, args))
        .collect()
}

/// Whether process `pid` (still there) has `args` one after another.
pub fn runs_with(pid: u32, args: &[&str]) -> bool {
    let Ok(cmd) = fs::read(format!("/proc/{pid}/cmdline")) else { return false };
    let argv: Vec<&[u8]> = cmd.split(|b| *b == 0).collect();
    !args.is_empty() && argv.windows(args.len()).any(|w| w.iter().zip(args).all(|(a, b)| *a == b.as_bytes()))
}

/// The process that is `inner` in its own pid namespace and whose command
/// line mentions `text` (a profile, a path), as this process sees it. A
/// program started in a cage (bubblewrap's `--unshare-pid`) writes down its
/// pid in there (a lock file), which out here is nobody or someone else.
/// Where several match, the least nested: what it starts in pid namespaces
/// of its own is deeper (Chrome's sandboxed renderers, which mention its
/// profile too and may have the same pid in theirs). Command lines are
/// searched as bytes: a program may join its words into one title (Chrome
/// does).
pub fn known_inside_as(inner: u32, text: &str) -> Option<u32> {
    let mentions = |pid: u32| fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| c.windows(text.len()).any(|w| w == text.as_bytes()));
    let levels = |pid: u32| fs::read_to_string(format!("/proc/{pid}/status")).ok().and_then(|s| ns_pids(&s));
    // Uncaged, the pid is its own: no need to look further.
    if levels(inner).is_some_and(|l| l == [inner]) && mentions(inner) {
        return Some(inner);
    }
    let procs = fs::read_dir("/proc").ok()?;
    procs
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| levels(pid).filter(|l| l.last() == Some(&inner)).map(|l| (pid, l.len())))
        .filter(|&(pid, _)| mentions(pid))
        .min_by_key(|&(_, depth)| depth)
        .map(|(pid, _)| pid)
}

/// A process's pids from `/proc/PID/status` (`NSpid:`), outermost first:
/// one per pid namespace it is in, from this one's down to its own.
fn ns_pids(status: &str) -> Option<Vec<u32>> {
    let line = status.lines().find_map(|l| l.strip_prefix("NSpid:"))?;
    let pids: Vec<u32> = line.split_whitespace().filter_map(|p| p.parse().ok()).collect();
    (!pids.is_empty()).then_some(pids)
}

/// How [`end`] ended a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It closed after SIGTERM.
    Asked,
    /// It ignored SIGTERM for the time given and was killed.
    Killed,
    /// It is still there even after SIGKILL (stuck in the kernel).
    Stuck,
}

/// End process `pid`: SIGTERM, up to `polite` to close, then SIGKILL.
pub fn end(pid: u32, polite: Duration) -> Ended {
    signal(pid, libc::SIGTERM);
    if exited(pid, polite) {
        return Ended::Asked;
    }
    signal(pid, libc::SIGKILL);
    if exited(pid, KILL_WAIT) {
        Ended::Killed
    } else {
        Ended::Stuck
    }
}

fn signal(pid: u32, sig: libc::c_int) {
    // SAFETY: a plain syscall to a process of this user.
    unsafe { libc::kill(pid as libc::pid_t, sig) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn a_process_is_found_by_its_arguments_and_ended() {
        let mut child = Command::new("sleep").arg("1234.5678").spawn().unwrap();
        let pid = child.id();
        // Until it has exec'd, it has the test's command line.
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !runs_with(pid, &["1234.5678"]) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(runs_with(pid, &["1234.5678"]));
        assert!(!runs_with(pid, &["1234.5678", "more"]));
        assert!(with_args(&["sleep", "1234.5678"]).contains(&pid));
        // Reaped by a thread of its own, as a process that is not ours would be.
        let reaper = std::thread::spawn(move || child.wait());
        assert_eq!(end(pid, Duration::from_secs(5)), Ended::Asked);
        reaper.join().unwrap().unwrap();
        assert!(!with_args(&["sleep", "1234.5678"]).contains(&pid));
    }

    #[test]
    fn a_pid_in_a_cage_is_its_last_one() {
        assert_eq!(ns_pids("Name:\tchrome\nNSpid:\t48211\t3\nNSpgid:\t1\n"), Some(vec![48211, 3]));
        assert_eq!(ns_pids("NSpid:\t812\n"), Some(vec![812]));
        assert_eq!(ns_pids("Name:\tx\n"), None, "a kernel without NSpid");
    }

    #[test]
    fn a_process_is_known_by_its_own_pid_and_what_it_mentions() {
        let mut child = Command::new("/bin/sh").args(["-c", "sleep 30; :", "x", "--user-data-dir=/tmp/known-inside-as"]).spawn().unwrap();
        let pid = child.id();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !runs_with(pid, &["--user-data-dir=/tmp/known-inside-as"]) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(known_inside_as(pid, "/tmp/known-inside-as"), Some(pid));
        assert_eq!(known_inside_as(pid, "/tmp/something-else"), None, "that pid, but another program");
        assert_eq!(known_inside_as(std::process::id(), "/tmp/known-inside-as"), None, "a pid that is someone else");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(known_inside_as(pid, "/tmp/known-inside-as"), None, "gone");
    }

    #[test]
    fn one_that_ignores_sigterm_is_killed() {
        let mut child = Command::new("sh").args(["-c", "trap '' TERM; while :; do sleep 0.2; done"]).spawn().unwrap();
        let pid = child.id();
        std::thread::sleep(Duration::from_millis(200));
        let reaper = std::thread::spawn(move || child.wait());
        assert_eq!(end(pid, Duration::from_millis(300)), Ended::Killed);
        reaper.join().unwrap().unwrap();
    }
}
