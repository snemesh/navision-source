// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints the disks as the source reads them, to compare with `lsblk`.
//! Read-only: runs no operation. `NOVA_DISKS_FAKE=1` prints the fake server.
//!
//! cargo run -p nova-disks --example list

use nova_disks::{drive_segments, Content, Drive, Piece, Rotation, Volume};

fn size(bytes: u64) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < units.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", units[unit])
    }
}

fn content(v: &Volume) -> String {
    match &v.content {
        Content::Empty => "—".into(),
        Content::Filesystem { kind, .. } => kind.clone(),
        Content::Swap { active } => format!("swap{}", if *active { " (on)" } else { "" }),
        Content::Encrypted(c) => format!("{} ({})", c.kind, if c.cleartext.is_some() { "unlocked" } else { "locked" }),
        Content::LvmMember => "LVM2 PV".into(),
        Content::RaidMember(k) => k.clone(),
        Content::Other(u, k) => format!("{u}/{k}"),
    }
}

fn volume(v: &Volume, indent: &str) -> String {
    let mut line = format!("{indent}{:<16} {:>10}  {:<10}", v.preferred, size(v.size), content(v));
    if let Some(p) = &v.partition {
        let kind = nova_disks::parttype::name(&p.kind).unwrap_or(&p.kind);
        line += &format!("  #{} {kind}", p.number);
        if !p.name.is_empty() {
            line += &format!(" «{}»", p.name);
        }
    }
    if !v.label.is_empty() {
        line += &format!("  label={}", v.label);
    }
    if v.is_mounted() {
        line += &format!("  on {}", v.mount_points.join(", "));
    }
    if let Some(u) = v.usage {
        line += &format!("  used {} of {} ({} free)", size(u.used()), size(u.total), size(u.available));
    }
    if v.system {
        line += "  [system]";
    }
    if v.hidden {
        line += "  [hidden]";
    }
    line
}

fn drive(d: &Drive) {
    let kind = match d.rotation {
        Rotation::Solid => "SSD".to_string(),
        Rotation::Spinning(Some(rpm)) => format!("HDD {rpm} rpm"),
        Rotation::Spinning(None) => "HDD".to_string(),
    };
    let table = d.table.as_ref().map_or("no table", |t| t.as_str());
    println!("{} — {} {}, {:?}, {kind}, {table}{}", d.device, d.name(), size(d.size), d.connection, if d.system { "  [SYSTEM]" } else { "" });
    println!("    serial {}  revision {}  {}", d.serial, d.revision, d.id);
    match &d.health {
        Some(h) => {
            let temp = h.temperature_c.map_or("?".into(), |t| format!("{t:.0} °C"));
            let hours = h.power_on_hours.map_or("?".into(), |h| format!("{h} h"));
            let state = if h.failing { format!("FAILING {:?}", h.warnings) } else { "OK".into() };
            println!("    health {state}, {temp}, powered on {hours}, last self-test «{}»", h.self_test.status);
        }
        None => println!("    health: not reported (SMART {:?})", d.smart),
    }
    for v in &d.volumes {
        println!("{}", volume(v, "    "));
    }
    let bar: Vec<String> = drive_segments(d)
        .iter()
        .map(|s| match s.piece {
            Piece::Part(i) => format!("[{} {}]", d.volumes[i].device.trim_start_matches("/dev/"), size(s.size)),
            Piece::Free => format!("[free {}]", size(s.size)),
            Piece::Unallocated => format!("[unallocated {}]", size(s.size)),
        })
        .collect();
    println!("    bar: {}", bar.join(" "));
}

/// `--watch`: runs the service and prints a line per event until Ctrl+C
/// (plug in a USB stick, mount something in Files…).
fn watch() {
    let (_disks, events) = nova_disks::Disks::start(nova_disks::open(), || {});
    for event in events.iter() {
        match event {
            nova_disks::Event::Snapshot(s) => {
                let mounted = s.volumes().filter(|v| v.is_mounted()).count();
                let jobs: Vec<String> = s.jobs.iter().map(|j| format!("{} {:.0}%", j.operation, j.progress.unwrap_or(0.0) * 100.0)).collect();
                println!("snapshot: {} drives, {} volumes mounted, jobs {jobs:?}", s.drives.len(), mounted);
            }
            other => println!("{other:?}"),
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "--watch") {
        return watch();
    }
    let mut source = nova_disks::open();
    let snap = match source.read() {
        Ok(snap) => snap,
        Err(err) => {
            eprintln!("cannot read the disks: {err}");
            std::process::exit(1);
        }
    };
    for d in &snap.drives {
        drive(d);
        println!();
    }
    println!("Other devices:");
    for v in &snap.others {
        println!("{}", volume(v, "    "));
        for b in &v.backing {
            println!("        on {b}");
        }
    }
    for j in &snap.jobs {
        println!("Job {} {:?}", j.operation, j.progress);
    }
    let fs: Vec<String> = snap.filesystems.iter().map(|f| if f.can_format { f.kind.clone() } else { format!("{} (needs {})", f.kind, f.missing) }).collect();
    println!("\nCan format: {}", fs.join(", "));
    println!("Encryption: {}", snap.encryption.join(", "));
}
