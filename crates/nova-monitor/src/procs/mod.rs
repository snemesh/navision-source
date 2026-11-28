// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Every process, grouped into the programs the user knows: how much of
//! the processor, memory and drives each takes since the last sample, who
//! started it, and how it can be restarted.

pub mod group;
pub mod read;

pub use group::Kind;

use read::{Identity, Stat};
use std::{collections::HashMap, time::Instant};

/// One process this sample.
#[derive(Debug, Clone, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub comm: String,
    pub cmdline: Vec<String>,
    pub uid: u32,
    /// Its share of the whole processor since the last sample, 0..=1.
    pub cpu: f32,
    pub rss: u64,
    /// Bytes a second it made the drives read and write.
    pub read: f64,
    pub write: f64,
    pub threads: u32,
    /// Seconds since it started.
    pub age: u64,
}

/// How a group comes back.
#[derive(Debug, Clone, PartialEq)]
pub enum Restart {
    /// `systemctl --user restart` the unit.
    UserUnit(String),
    /// End it and start its head's command again in its folder.
    Relaunch { argv: Vec<String>, cwd: Option<String> },
    /// It is NovaOS's session itself: restarting it restarts NovaOS.
    Session,
    /// A system service: root restarts it (`systemctl restart unit`).
    Root(String),
    /// Not with a click: an agent at work, the terminal holding the
    /// user's shells, this window itself, a program started from a shell.
    /// It may still be ended.
    No,
}

/// A program: one or more processes.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    /// The systemd unit (empty when it has none of its own).
    pub unit: String,
    /// Who started it, in words.
    pub starter: String,
    /// The folder its head works in (agents: the project).
    pub cwd: Option<String>,
    /// Its processes, the busiest first; the head (the oldest at the top
    /// of its tree) is `procs[head]`.
    pub procs: Vec<Proc>,
    pub head: usize,
    pub restart: Restart,
    /// Owned by the user: it may be ended without root.
    pub own: bool,
    pub cpu: f32,
    pub rss: u64,
    pub read: f64,
    pub write: f64,
    pub threads: u32,
}

impl Group {
    pub fn head(&self) -> &Proc {
        &self.procs[self.head]
    }

    pub fn pids(&self) -> impl Iterator<Item = u32> + '_ {
        self.procs.iter().map(|p| p.pid)
    }
}

/// All processes this sample.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub groups: Vec<Group>,
    /// Processes in all, kernel threads included.
    pub count: usize,
    pub threads: u32,
}

#[derive(Debug, Default)]
struct Seen {
    id: Option<Identity>,
    /// Ticks at the last sample; `None` until the process is seen once.
    ticks: Option<u64>,
    io: Option<(u64, u64)>,
}

/// Reads `/proc` on every sample; what does not change while a process
/// lives is read once (by pid and start time, so a reused pid is read again).
#[derive(Debug)]
pub struct Procs {
    seen: HashMap<(u32, u64), Seen>,
    last: Option<Instant>,
    own_uid: u32,
    /// This process: its own group is not restarted from itself.
    me: u32,
    page: u64,
    hz: f64,
}

impl Default for Procs {
    fn default() -> Self {
        // Safety: plain libc queries without arguments that can be wrong.
        let (uid, page, hz) = unsafe { (libc::getuid(), libc::sysconf(libc::_SC_PAGESIZE), libc::sysconf(libc::_SC_CLK_TCK)) };
        Self::new(uid, page.max(1) as u64, hz.max(1) as f64)
    }
}

impl Procs {
    pub fn new(own_uid: u32, page: u64, hz: f64) -> Self {
        Self { seen: HashMap::new(), last: None, own_uid, me: std::process::id(), page, hz }
    }

    /// The process table at `at`; `cpus` threads share the processor.
    pub fn sample(&mut self, root: &crate::fs::Root, at: Instant, cpus: usize) -> Table {
        let secs = self.last.map(|l| at.duration_since(l).as_secs_f64()).filter(|s| *s > 0.05);
        self.last = Some(at);
        let uptime = root.text("proc/uptime").and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0);
        let mut now: Vec<(u32, Stat)> = Vec::new();
        let mut alive = HashMap::with_capacity(self.seen.len());
        let mut rates: HashMap<u32, (f32, f64, f64)> = HashMap::new();
        for pid in read::pids(root) {
            let Some((comm, stat)) = read::stat(root, pid, self.page) else { continue };
            let mut seen = self.seen.remove(&(pid, stat.start)).unwrap_or_default();
            let id = seen.id.take().unwrap_or_else(|| read::identity(root, pid, comm, stat.ppid));
            let io = (id.uid == self.own_uid).then(|| read::io_bytes(root, pid)).flatten();
            let (mut cpu, mut r, mut w) = (0.0, 0.0, 0.0);
            if let (Some(secs), Some(before)) = (secs, seen.ticks) {
                cpu = (stat.ticks.saturating_sub(before) as f64 / self.hz / secs / cpus.max(1) as f64).clamp(0.0, 1.0) as f32;
                if let (Some((r0, w0)), Some((r1, w1))) = (seen.io, io) {
                    r = r1.saturating_sub(r0) as f64 / secs;
                    w = w1.saturating_sub(w0) as f64 / secs;
                }
            }
            rates.insert(pid, (cpu, r, w));
            alive.insert((pid, stat.start), Seen { id: Some(id), ticks: Some(stat.ticks), io });
            now.push((pid, stat));
        }
        // Processes that went away are forgotten.
        self.seen = alive;
        let ids: HashMap<u32, (u32, &Identity)> =
            now.iter().filter_map(|(pid, st)| Some((*pid, (st.ppid, self.seen.get(&(*pid, st.start))?.id.as_ref()?)))).collect();
        let tree = group::Tree { procs: &ids, own_uid: self.own_uid };
        let mut groups: HashMap<String, (group::Place, Vec<Proc>)> = HashMap::new();
        let threads = now.iter().map(|(_, s)| s.threads).sum();
        for (pid, st) in &now {
            let Some(place) = tree.place(*pid) else { continue };
            let id = ids[pid].1;
            let (cpu, read, write) = rates[pid];
            let p = Proc {
                pid: *pid,
                ppid: st.ppid,
                comm: id.comm.clone(),
                cmdline: id.cmdline.clone(),
                uid: id.uid,
                cpu,
                rss: st.rss,
                read,
                write,
                threads: st.threads,
                age: (uptime - st.start as f64 / self.hz).max(0.0) as u64,
            };
            groups.entry(place.key.clone()).or_insert_with(|| (place, Vec::new())).1.push(p);
        }
        let mut out: Vec<Group> = groups.into_values().map(|(place, procs)| self.group(root, &tree, &ids, place, procs)).collect();
        out.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| b.rss.cmp(&a.rss)));
        Table { groups: out, count: now.len(), threads }
    }

    fn group(&self, root: &crate::fs::Root, tree: &group::Tree, ids: &HashMap<u32, (u32, &Identity)>, place: group::Place, mut procs: Vec<Proc>) -> Group {
        procs.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| b.rss.cmp(&a.rss)));
        let pids: std::collections::HashSet<u32> = procs.iter().map(|p| p.pid).collect();
        // The head: the agent's CLI, else the oldest whose parent is not in the group.
        let head = place.head.and_then(|h| procs.iter().position(|p| p.pid == h)).unwrap_or_else(|| {
            procs.iter().enumerate().filter(|(_, p)| !pids.contains(&p.ppid)).max_by_key(|(_, p)| p.age).map_or(0, |(i, _)| i)
        });
        let h = &procs[head];
        let id = ids[&h.pid].1;
        let own = procs.iter().all(|p| p.uid == self.own_uid);
        let restart = if group::SESSION.contains(&h.comm.as_str()) {
            Restart::Session
        } else if place.kind == Kind::Agent || group::KEEPERS.contains(&h.comm.as_str()) || pids.contains(&self.me) {
            Restart::No
        } else if !own {
            Restart::Root(id.unit.clone())
        } else if id.unit.ends_with(".service") {
            Restart::UserUnit(id.unit.clone())
        } else if id.unit.starts_with("app-") && id.unit.ends_with(".scope") && !id.cmdline.is_empty() {
            // A program started as an app (the dock, «Программы», a .desktop file):
            // it starts again the same way. One started from a shell belongs to it.
            Restart::Relaunch { argv: id.cmdline.clone(), cwd: read::cwd(root, h.pid) }
        } else {
            Restart::No
        };
        Group {
            starter: tree.starter(h.pid, place.kind),
            cwd: if own { read::cwd(root, h.pid) } else { None },
            unit: id.unit.clone(),
            cpu: procs.iter().map(|p| p.cpu).sum(),
            rss: procs.iter().map(|p| p.rss).sum(),
            read: procs.iter().map(|p| p.read).sum(),
            write: procs.iter().map(|p| p.write).sum(),
            threads: procs.iter().map(|p| p.threads).sum(),
            key: place.key,
            name: place.name,
            kind: place.kind,
            procs,
            head,
            restart,
            own,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::fake::Fake;
    use std::time::Duration;

    fn proc(f: &Fake, pid: u32, ppid: u32, comm: &str, ticks: u64, unit: &str) {
        let stat = format!("{pid} ({comm}) S {ppid} {pid} {pid} 0 -1 0 0 0 0 0 {ticks} 0 0 0 20 0 3 0 100 1000 25");
        f.file(&format!("proc/{pid}/stat"), &stat)
            .file(&format!("proc/{pid}/status"), "Name:\tx\nUid:\t1000\t1000\t1000\t1000\n")
            .file(&format!("proc/{pid}/cmdline"), &format!("{comm}\0--flag\0"))
            .file(&format!("proc/{pid}/cgroup"), &format!("0::/user.slice/{unit}\n"))
            .file(&format!("proc/{pid}/io"), "read_bytes: 0\nwrite_bytes: 0\n");
    }

    #[test]
    fn groups_share_the_processor_between_two_samples() {
        let f = Fake::new("procs");
        f.file("proc/uptime", "1000.0 0\n");
        proc(&f, 300, 1, "chrome", 100, "app-nova-chrome-300.scope");
        proc(&f, 301, 300, "chrome", 100, "app-nova-chrome-300.scope");
        proc(&f, 400, 1, "pipewire", 10, "pipewire.service");
        f.file("proc/2/stat", "2 (kthreadd) S 0 0 0 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 1 0 0");
        let root = f.root();
        let mut procs = Procs::new(1000, 4096, 100.0);
        let t0 = Instant::now();
        let first = procs.sample(&root, t0, 4);
        assert_eq!(first.count, 4, "kthreadd counts as a process");
        assert_eq!(first.groups.len(), 2, "but is in no group");
        // Over 1 s, chrome's two processes took 100 + 100 ticks of 4 × 100.
        proc(&f, 300, 1, "chrome", 200, "app-nova-chrome-300.scope");
        proc(&f, 301, 300, "chrome", 200, "app-nova-chrome-300.scope");
        let second = procs.sample(&root, t0 + Duration::from_secs(1), 4);
        let chrome = second.groups.iter().find(|g| g.name == "Chrome").expect("chrome");
        assert!((chrome.cpu - 0.5).abs() < 1e-4, "{}", chrome.cpu);
        assert_eq!(chrome.head().pid, 300, "the process at the top of its tree leads");
        assert_eq!(chrome.rss, 2 * 25 * 4096);
        assert_eq!(chrome.kind, Kind::App);
        assert!(matches!(chrome.restart, Restart::Relaunch { ref argv, .. } if argv == &["chrome", "--flag"]));
        let sound = second.groups.iter().find(|g| g.name == "Звук").expect("sound");
        assert_eq!(sound.restart, Restart::UserUnit("pipewire.service".into()));
        assert_eq!(second.groups[0].name, "Chrome", "the busiest first");
    }

    /// A process first seen with no ticks yet counts its next ticks in full.
    #[test]
    fn a_process_first_seen_idle_is_not_a_tick_short() {
        let f = Fake::new("procs-idle");
        f.file("proc/uptime", "1000.0 0\n");
        proc(&f, 300, 1, "x", 0, "app-x-1.scope");
        let root = f.root();
        let mut procs = Procs::new(1000, 4096, 100.0);
        let t0 = Instant::now();
        procs.sample(&root, t0, 1);
        proc(&f, 300, 1, "x", 50, "app-x-1.scope");
        let t = procs.sample(&root, t0 + Duration::from_secs(1), 1);
        let cpu = t.groups.iter().flat_map(|g| g.procs.iter()).find(|q| q.pid == 300).expect("pid 300").cpu;
        assert!((cpu - 0.5).abs() < 1e-4, "50 ticks of 100 in a second: {cpu}");
    }
}
