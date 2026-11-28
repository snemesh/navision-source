// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Мониторинг» with readings of its own (`NOVA_MONITOR_FAKE=1`), for
//! check scripts that compare two pictures of it (`scripts/check-remote-app`):
//! the machine's own readings change every second and no two pictures
//! would match. The window then takes [`READINGS`] made-up readings once,
//! when it opens, and reads nothing after: at rest it sends no frames.
//! The prints (`prints.rs`) lay out the same readings.

use crate::feed::Feed;
use nova_monitor::disks::{Drive, DriveKind, Mount};
use nova_monitor::journal::Journal;
use nova_monitor::mem::Memory;
use nova_monitor::net::Link;
use nova_monitor::procs::{Group, Kind, Proc, Restart, Table};
use nova_monitor::{Machine, Snapshot};
use std::time::Instant;

/// The environment variable that gives the window its readings of its own.
pub const ENV: &str = "NOVA_MONITOR_FAKE";
/// How many readings the window takes: the charts' minutes and a half.
pub const READINGS: usize = 90;

/// Whether `NOVA_MONITOR_FAKE` is set (to anything but `0` or empty).
pub fn on() -> bool {
    !matches!(std::env::var(ENV).ok().as_deref(), None | Some("") | Some("0"))
}

/// What the window shows with readings of its own: [`READINGS`] of them
/// and an empty journal, read once.
pub fn feed() -> Feed {
    let mut feed = Feed::default();
    for i in 0..READINGS {
        feed.take(reading(i));
    }
    feed.journal(Ok(Journal::default()), Instant::now());
    feed
}

const GB: u64 = 1 << 30;

fn group(key: &str, name: &str, kind: Kind, cpu: f32, rss: u64, pid: u32) -> Group {
    let cmdline = vec![format!("/usr/bin/{key}")];
    let head = Proc { pid, ppid: 1, comm: key.into(), cmdline, uid: 1000, cpu, rss, read: 1200.0, write: 300.0, threads: 4, age: 3600 };
    Group {
        key: key.into(),
        name: name.into(),
        kind,
        unit: String::new(),
        starter: "Вы".into(),
        cwd: None,
        procs: vec![head],
        head: 0,
        restart: Restart::No,
        own: true,
        cpu,
        rss,
        read: 1200.0,
        write: 300.0,
        threads: 4,
    }
}

/// The `i`-th reading of a machine that works a little harder each second.
pub fn reading(i: usize) -> Snapshot {
    let t = i as f32;
    let wave = |k: f32| (0.3 + 0.25 * (t * k).sin()).clamp(0.0, 1.0);
    let groups = vec![
        group("firefox", "Firefox", Kind::App, wave(0.3) * 0.4, 2 * GB, 2001),
        group("claude", "Claude Code", Kind::Agent, wave(0.5) * 0.2, GB / 2, 2002),
        group("nova-comp", "NovaOS", Kind::Nova, 0.06, GB / 3, 2003),
        group("pipewire", "Звук", Kind::System, 0.01, GB / 20, 2004),
        group("cargo", "cargo build", Kind::App, wave(0.9) * 0.5, 3 * GB, 2005),
    ];
    Snapshot {
        machine: Machine {
            host: "nova".into(),
            os: "Ubuntu 26.04 LTS".into(),
            kernel: "6.17.0".into(),
            cpu_model: "AMD Ryzen 9 7950X".into(),
            threads: 16,
            cpu_max_ghz: Some(5.7),
            hypervisor: None,
        },
        uptime: 93_784 + i as u64,
        cpu: wave(0.4),
        threads: (0..16).map(|k| wave(0.2 + k as f32 * 0.05)).collect(),
        load: Some([1.2, 0.9, 0.7]),
        ghz: Some(4.2),
        memory: Memory {
            total: 64 * GB,
            used: 21 * GB + i as u64 * 1_000_000,
            cache: 12 * GB,
            available: 40 * GB,
            swap_total: 8 * GB,
            swap_used: GB / 4,
            pressure: 0.02,
        },
        drives: vec![Drive {
            name: "nvme0n1".into(),
            model: "Samsung SSD 990 PRO".into(),
            kind: DriveKind::Nvme,
            size: 2000 * GB,
            mounts: vec![Mount { path: "/".into(), fs: "ext4".into(), total: 1800 * GB, free: 900 * GB, read_only: false }],
            read: 4e6 * wave(0.7) as f64,
            write: 1e6,
            busy: 0.1,
        }],
        links: vec![Link {
            name: "eth0".into(),
            wireless: false,
            up: true,
            main: true,
            address: Some("192.0.2.36".into()),
            down: 2e5 * wave(0.6) as f64,
            up_rate: 4e4,
            received: 9 * GB,
            sent: GB,
            dropped: 0,
            speed: Some(1000),
        }],
        procs: Table { groups, count: 412, threads: 2048 },
        ..Default::default()
    }
}
