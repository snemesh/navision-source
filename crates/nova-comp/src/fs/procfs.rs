// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What `/proc/<pid>/stat` tells of a client's process: its parent and when
//! it started (a pid used again later is another process).

/// `/proc/<pid>/stat`, empty when the process is gone.
pub fn stat(pid: u32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default()
}

/// The fields after the name in a stat line (the name may hold spaces and
/// parentheses): field 3, the state, comes first.
fn fields(stat: &str) -> impl Iterator<Item = &str> {
    stat.rsplit_once(')').map_or("", |(_, rest)| rest).split_whitespace()
}

/// The parent's pid in a `/proc/PID/stat` line.
pub fn parent_pid(stat: &str) -> Option<u32> {
    fields(stat).nth(1)?.parse().ok()
}

/// When the process started, in clock ticks since boot (field 22): with the
/// pid, it names one process for the whole boot.
pub fn start_time(stat: &str) -> Option<u64> {
    fields(stat).nth(19)?.parse().ok()
}

/// The process's cgroup v2 path (`/user.slice/…/app-….scope`): the systemd
/// scope NovaOS started it in, with everything it started. `None` when it
/// is gone.
pub fn cgroup(pid: u32) -> Option<String> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    unified(&text).map(str::to_owned)
}

/// The cgroup v2 line of a `/proc/PID/cgroup` (`0::PATH`).
fn unified(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.strip_prefix("0::")).filter(|p| !p.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parent_of_a_process_is_read_past_its_name() {
        assert_eq!(parent_pid("4242 (Xwayland) S 1000 4242 4242 0 -1"), Some(1000));
        assert_eq!(parent_pid("7 (a (b) c) R 1 7 7"), Some(1));
        assert_eq!(parent_pid(""), None);
        let me = stat(std::process::id());
        assert_eq!(parent_pid(&me), Some(std::os::unix::process::parent_id()));
    }

    #[test]
    fn a_process_keeps_its_start_time() {
        let line = "7 (a) b) S 1 7 7 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 123456 1000 10";
        assert_eq!(start_time(line), Some(123456));
        let me = stat(std::process::id());
        assert!(start_time(&me).is_some_and(|t| t > 0));
        assert_eq!(start_time(&me), start_time(&stat(std::process::id())), "the same process, the same start");
        assert_eq!(start_time(""), None);
    }

    #[test]
    fn the_unified_cgroup_is_read() {
        assert_eq!(unified("0::/user.slice/app.slice/run-p5-i6.scope\n"), Some("/user.slice/app.slice/run-p5-i6.scope"));
        assert_eq!(unified("1:name=systemd:/x\n0::/y\n"), Some("/y"));
        assert_eq!(unified(""), None);
        assert!(cgroup(std::process::id()).is_some(), "this test's own");
    }
}
