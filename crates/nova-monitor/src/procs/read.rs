// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One process as `/proc/<pid>` tells it: its name, parent, owner, unit,
//! command line, threads, memory, processor ticks and I/O bytes.

use crate::fs::Root;

/// What does not change while a process lives: read once.
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    pub comm: String,
    pub uid: u32,
    pub cmdline: Vec<String>,
    /// The systemd unit it runs in (`pipewire.service`,
    /// `app-nova-chrome-123.scope`), from its cgroup's last part.
    pub unit: String,
    /// A kernel thread: no command line, a child of kthreadd.
    pub kernel: bool,
}

/// What changes: read on every sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stat {
    pub ppid: u32,
    pub threads: u32,
    /// Its own resident memory, bytes: `statm`'s resident less shared
    /// (libraries, files, shared memory), so a group's sum does not count a
    /// shared page once for every process mapping it. `stat`'s whole
    /// resident when `statm` cannot be read.
    pub rss: u64,
    /// User and system ticks since it started.
    pub ticks: u64,
    /// Ticks after boot when it started: with the pid, who it is.
    pub start: u64,
}

/// `/proc/<pid>/stat`. The name sits in parentheses and may hold spaces
/// and parentheses itself, so the fields count from its last `)`.
pub fn parse_stat(text: &str) -> Option<(String, u32, u64, u32, u64, u64)> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_string();
    let rest: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // rest[0] is field 3 (state).
    let f = |n: usize| rest.get(n - 3).and_then(|x| x.parse::<u64>().ok());
    let ticks = f(14)? + f(15)?;
    Some((comm, f(4)? as u32, ticks, f(20)? as u32, f(22)?, f(24)?))
}

/// The unit of a cgroup v2 path: its last part that is a unit.
pub fn unit_of(cgroup: &str) -> String {
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::")).unwrap_or("");
    path.rsplit('/').find(|p| p.ends_with(".service") || p.ends_with(".scope") || p.ends_with(".slice")).unwrap_or("").to_string()
}

fn io(text: &str) -> Option<(u64, u64)> {
    let get = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.trim().parse::<u64>().ok());
    Some((get("read_bytes:")?, get("write_bytes:")?))
}

pub fn stat(root: &Root, pid: u32, page: u64) -> Option<(String, Stat)> {
    let (comm, ppid, ticks, threads, start, rss_pages) = parse_stat(&root.text(&format!("proc/{pid}/stat"))?)?;
    let own = root.text(&format!("proc/{pid}/statm")).and_then(|t| own_pages(&t)).unwrap_or(rss_pages);
    Some((comm, Stat { ppid, threads, rss: own * page, ticks, start }))
}

/// `/proc/<pid>/statm` (size resident shared …, in pages): resident less shared.
fn own_pages(text: &str) -> Option<u64> {
    let mut w = text.split_whitespace().skip(1).map(|x| x.parse::<u64>().ok());
    let (resident, shared) = (w.next()??, w.next()??);
    Some(resident.saturating_sub(shared))
}

pub fn identity(root: &Root, pid: u32, comm: String, ppid: u32) -> Identity {
    let dir = format!("proc/{pid}");
    let uid = root
        .text(&format!("{dir}/status"))
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("Uid:")?.split_whitespace().next()?.parse().ok()))
        .unwrap_or(0);
    let cmdline: Vec<String> = root
        .text(&format!("{dir}/cmdline"))
        .map(|c| c.split('\0').filter(|a| !a.is_empty()).map(str::to_string).collect())
        .unwrap_or_default();
    let unit = root.text(&format!("{dir}/cgroup")).map(|c| unit_of(&c)).unwrap_or_default();
    let kernel = cmdline.is_empty() && (ppid == 2 || pid == 2);
    Identity { comm, uid, cmdline, unit, kernel }
}

/// Bytes the process made the drives read and write; only the user's own
/// processes say (another user's `io` is closed).
pub fn io_bytes(root: &Root, pid: u32) -> Option<(u64, u64)> {
    io(&root.text(&format!("proc/{pid}/io"))?)
}

/// The folder it works in (the user's own processes), `~` for home.
pub fn cwd(root: &Root, pid: u32) -> Option<String> {
    std::fs::read_link(root.path(&format!("proc/{pid}/cwd"))).ok().map(|p| p.to_string_lossy().into_owned())
}

/// Every pid in `/proc`.
pub fn pids(root: &Root) -> Vec<u32> {
    root.names("proc").into_iter().filter_map(|n| n.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_memory_leaves_shared_out() {
        assert_eq!(own_pages("90000 5000 1200 300 0 4000 0\n"), Some(3800));
        assert_eq!(own_pages("garbage"), None);
    }

    #[test]
    fn stat_fields_count_from_the_last_parenthesis() {
        let line = "52190 (rustc (x) y) R 52011 52011 1 0 -1 4194304 1 0 0 0 1500 300 0 0 20 0 9 0 777 1000000 2560 18446744073709551615";
        let (comm, ppid, ticks, threads, start, rss) = parse_stat(line).expect("parses");
        assert_eq!(comm, "rustc (x) y");
        assert_eq!((ppid, ticks, threads, start, rss), (52011, 1800, 9, 777, 2560));
    }

    #[test]
    fn unit_is_the_last_unit_of_the_cgroup() {
        assert_eq!(unit_of("0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-nova-chrome-88.scope\n"), "app-nova-chrome-88.scope");
        assert_eq!(unit_of("0::/system.slice/systemd-udevd.service/udev\n"), "systemd-udevd.service", "a sub-cgroup of a service is the service");
        assert_eq!(unit_of("0::/\n"), "");
    }

    #[test]
    fn io_bytes() {
        assert_eq!(io("rchar: 1\nwchar: 2\nread_bytes: 4096\nwrite_bytes: 8192\n"), Some((4096, 8192)));
    }
}
