// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the bright widgets say, from a reading: the four rings of the
//! pulse, the agents at work, the programs by memory (small ones in
//! «Прочее», so no tile is too small to name), the drives as rings, the
//! fans. Pure: the painters decide how it looks.

use crate::feed::Feed;
use crate::ui::look::{self, Pair};
use crate::words;
use nova_monitor::procs::Kind as ProcKind;
use nova_monitor::Snapshot;
use nova_theme::Color;

/// One ring of «Пульс системы».
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    pub name: &'static str,
    pub share: f32,
    pub value: String,
    pub colors: Pair,
}

/// Power a full ring stands for, W: a desktop under load draws about this
/// much at the package (the ring stops full beyond it).
const FULL_POWER: f32 = 250.0;

/// Processor, graphics, memory and power, outermost first; a reading the
/// machine does not give is an empty ring with «—».
pub fn pulse(s: &Snapshot, feed: &Feed) -> [Ring; 4] {
    let m = &s.memory;
    let mem = if m.total > 0 { m.used as f32 / m.total as f32 } else { 0.0 };
    let watts = s.power.map(|p| p.package);
    [
        Ring { name: "Процессор", share: s.cpu, value: words::pct(s.cpu), colors: look::CPU },
        Ring { name: "Графика", share: feed.gpu_busy.unwrap_or(0.0), value: feed.gpu_busy.map_or("—".into(), words::pct), colors: look::GPU },
        Ring { name: "Память", share: mem, value: nova_words::memory(m.used), colors: look::MEMORY },
        Ring { name: "Энергия", share: watts.map_or(0.0, |w| w / FULL_POWER), value: watts.map_or("—".into(), words::watts), colors: look::POWER },
    ]
}

/// An agent at work, or waiting.
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    pub name: String,
    /// The project's folder name.
    pub project: String,
    /// Its share of the whole processor.
    pub cpu: f32,
    /// Busy now: it takes some of the processor.
    pub busy: bool,
    /// Seconds since its head started.
    pub age: u64,
    pub colors: Pair,
}

/// An agent above this share of the whole processor is at work, not waiting for its user.
const BUSY: f32 = 0.005;

/// The agents running, the busiest first.
pub fn agents(s: &Snapshot) -> Vec<Agent> {
    let mut out: Vec<Agent> = s
        .procs
        .groups
        .iter()
        .filter(|g| g.kind == ProcKind::Agent)
        .map(|g| {
            let project = g.cwd.as_deref().and_then(|c| c.rsplit('/').find(|p| !p.is_empty())).unwrap_or("").to_string();
            let age = g.procs.get(g.head).map_or(0, |p| p.age);
            Agent { name: g.name.clone(), project, cpu: g.cpu, busy: g.cpu >= BUSY, age, colors: agent_colors(&g.name) }
        })
        .collect();
    out.sort_by(|a, b| b.busy.cmp(&a.busy).then(b.cpu.total_cmp(&a.cpu)).then(a.age.cmp(&b.age)));
    out
}

/// An agent's orb: Claude's clay, the others their own.
fn agent_colors(name: &str) -> Pair {
    match name {
        "Claude Code" => [Color::hex(0xFFE3D3), Color::hex(0xE58F73)],
        "Codex" => [Color::hex(0xDDFBF0), Color::hex(0x2FA57C)],
        "Gemini CLI" => [Color::hex(0xD6E6FF), Color::hex(0x5D86F0)],
        _ => [Color::hex(0xE9E1FF), Color::hex(0x7C5CFF)],
    }
}

/// A tile of «Кто занял память».
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub name: String,
    pub bytes: u64,
    pub colors: Pair,
}

/// A program below this much memory goes into «Прочее»: a tile for it would be too small to name.
pub const SMALL: u64 = 1536 << 20;
/// At most this many programs get tiles of their own.
const BLOCKS: usize = 6;

/// The programs holding the most memory, then «Прочее»: the rest of what
/// is in use, so the tiles add up to it.
pub fn memmap(s: &Snapshot) -> Vec<Block> {
    let mut groups: Vec<_> = s.procs.groups.iter().filter(|g| g.rss >= SMALL).collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.rss));
    let mut out: Vec<Block> = groups.iter().take(BLOCKS).map(|g| Block { name: g.name.clone(), bytes: g.rss, colors: look::kind(g.kind) }).collect();
    let named: u64 = out.iter().map(|b| b.bytes).sum();
    let rest = s.memory.used.saturating_sub(named);
    if rest > 0 {
        out.push(Block { name: "Прочее".into(), bytes: rest, colors: [Color::hex(0xB7BCCB), Color::hex(0x5A6078)] });
    }
    out
}

/// A drive as a ring.
#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub name: String,
    pub share: f32,
    pub free: u64,
    pub colors: Pair,
}

/// The drives one can write to, the one holding `/` first.
pub fn disks(s: &Snapshot) -> Vec<Disk> {
    const COLORS: [Pair; 4] = [look::CPU, look::NET, look::MEMORY, look::POWER];
    let mut drives: Vec<_> = s.drives.iter().filter(|d| d.writable().1 > 0).collect();
    drives.sort_by_key(|d| !d.mounts.iter().any(|m| m.path == "/"));
    drives
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let (used, cap) = d.writable();
            let share = used as f32 / cap as f32;
            let name = d.main_mount().map_or_else(|| look::drive_name(d), |m| mount_name(&m.path));
            let colors = if share >= 0.85 { look::fullness(share) } else { COLORS[i % COLORS.len()] };
            Disk { name, share, free: cap.saturating_sub(used), colors }
        })
        .collect()
}

/// A mount point in a word: «Система» for `/`, else its last folder.
fn mount_name(path: &str) -> String {
    match path {
        "/" => "Система".into(),
        p => p.rsplit('/').find(|s| !s.is_empty()).unwrap_or(p).to_string(),
    }
}

/// Rpm a fan turns at, at most, for the bars beside it.
pub const FAN_TOP: f32 = 3000.0;

#[cfg(test)]
mod tests {
    use super::*;
    use nova_monitor::disks::{Drive, DriveKind, Mount};
    use nova_monitor::mem::Memory;
    use nova_monitor::procs::{Group, Proc, Restart, Table};

    fn group(name: &str, kind: ProcKind, cpu: f32, rss: u64, cwd: Option<&str>) -> Group {
        let head = Proc { pid: 1, ppid: 0, comm: name.into(), cmdline: vec![], uid: 1000, cpu, rss, read: 0.0, write: 0.0, threads: 1, age: 125 };
        Group {
            key: name.into(),
            name: name.into(),
            kind,
            unit: String::new(),
            starter: String::new(),
            cwd: cwd.map(Into::into),
            procs: vec![head],
            head: 0,
            restart: Restart::No,
            own: true,
            cpu,
            rss,
            read: 0.0,
            write: 0.0,
            threads: 1,
        }
    }

    const GB: u64 = 1 << 30;

    fn snap(groups: Vec<Group>) -> Snapshot {
        let memory = Memory { total: 64 * GB, used: 20 * GB, ..Default::default() };
        Snapshot { procs: Table { groups, count: 9, threads: 9 }, memory, ..Default::default() }
    }

    #[test]
    fn small_programs_go_into_the_rest_and_the_tiles_add_up_to_what_is_used() {
        let s = snap(vec![
            group("Chrome", ProcKind::App, 0.0, 6 * GB, None),
            group("nova-comp", ProcKind::Nova, 0.0, GB, None),
            group("Сборка", ProcKind::App, 0.0, 9 * GB, None),
        ]);
        let m = memmap(&s);
        let names: Vec<&str> = m.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["Сборка", "Chrome", "Прочее"], "a 1 GB program has no tile of its own");
        assert_eq!(m.iter().map(|b| b.bytes).sum::<u64>(), 20 * GB);
    }

    #[test]
    fn agents_at_work_come_first_with_their_project() {
        let s = snap(vec![
            group("Codex", ProcKind::Agent, 0.0, GB, Some("/home/u/projects/site")),
            group("Claude Code", ProcKind::Agent, 0.04, GB, Some("/home/u/projects/NovaOS/")),
            group("Chrome", ProcKind::App, 0.3, GB, None),
        ]);
        let a = agents(&s);
        assert_eq!(a.len(), 2, "programs are not agents");
        assert_eq!((a[0].name.as_str(), a[0].project.as_str(), a[0].busy), ("Claude Code", "NovaOS", true));
        assert_eq!((a[1].project.as_str(), a[1].busy, a[1].age), ("site", false, 125));
    }

    #[test]
    fn the_system_drive_comes_first_and_a_full_one_turns_warm() {
        let mount = |path: &str, total: u64, free: u64| Mount { path: path.into(), fs: "ext4".into(), total, free, read_only: false };
        let drive = |name: &str, m: Mount| Drive { name: name.into(), model: String::new(), kind: DriveKind::Nvme, size: m.total, mounts: vec![m], read: 0.0, write: 0.0, busy: 0.0 };
        let s = Snapshot { drives: vec![drive("sdb", mount("/srv/storage", 100, 5)), drive("nvme0n1", mount("/", 100, 30))], ..Default::default() };
        let d = disks(&s);
        assert_eq!((d[0].name.as_str(), d[0].free), ("Система", 30));
        assert_eq!(d[1].name, "storage");
        assert_eq!(d[1].colors, look::fullness(0.95), "95 % full: warm");
    }

    #[test]
    fn pulse_says_what_the_machine_does_not_give() {
        let r = pulse(&Snapshot::default(), &Feed::default());
        assert_eq!(r[1].value, "—");
        assert_eq!(r[3].value, "—");
        assert_eq!(r.map(|r| r.name), ["Процессор", "Графика", "Память", "Энергия"]);
    }
}
