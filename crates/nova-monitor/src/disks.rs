// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Drives: what they are (`/sys/block`), how fast they read and write
//! (`/proc/diskstats` between two samples), and the space of the file
//! systems mounted from them (`/proc/self/mounts`, `statvfs`), an LVM
//! volume counted on the drive under it.

use crate::fs::Root;
use std::{collections::HashMap, time::Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Nvme,
    Ssd,
    Hdd,
    /// A removable one: a USB stick, a card.
    Usb,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mount {
    pub path: String,
    pub fs: String,
    pub total: u64,
    pub free: u64,
    /// Mounted read-only (a squashfs snap, an ISO): always «full», never filling.
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    /// The kernel's name: `nvme0n1`, `sda`.
    pub name: String,
    pub model: String,
    pub kind: DriveKind,
    pub size: u64,
    /// File systems on it, the biggest first.
    pub mounts: Vec<Mount>,
    /// Bytes a second since the last sample.
    pub read: f64,
    pub write: f64,
    /// Share of the time it was busy, 0..=1.
    pub busy: f32,
}

impl Drive {
    /// The mount it is known by: `/` if it holds it, else its biggest one.
    pub fn main_mount(&self) -> Option<&Mount> {
        self.mounts.iter().find(|m| m.path == "/").or(self.mounts.first())
    }

    pub fn used(&self) -> u64 {
        self.mounts.iter().map(|m| m.total.saturating_sub(m.free)).sum()
    }

    pub fn capacity(&self) -> u64 {
        self.mounts.iter().map(|m| m.total).sum()
    }

    /// Used and all bytes of the mounts that can still fill up (not read-only).
    pub fn writable(&self) -> (u64, u64) {
        self.mounts.iter().filter(|m| !m.read_only).fold((0, 0), |(u, t), m| (u + m.total.saturating_sub(m.free), t + m.total))
    }

    /// The controller the drive's temperature sensor sits on (`nvme0` for `nvme0n1`).
    pub fn controller(&self) -> &str {
        match self.name.strip_prefix("nvme") {
            Some(rest) => rest.find('n').map_or(&self.name[..], |i| &self.name[..4 + i]),
            None => &self.name,
        }
    }
}

/// Sectors read and written and ms busy, since boot.
#[derive(Debug, Clone, Copy)]
struct Counters {
    read: u64,
    write: u64,
    busy_ms: u64,
    at: Instant,
}

#[derive(Debug, Default)]
pub struct Disks {
    last: HashMap<String, Counters>,
}

/// `/proc/diskstats`: name → (sectors read, sectors written, ms doing I/O).
pub fn parse_diskstats(text: &str) -> HashMap<String, (u64, u64, u64)> {
    text.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let n = |i: usize| w.get(i).and_then(|x| x.parse::<u64>().ok());
            Some((w.get(2)?.to_string(), (n(5)?, n(9)?, n(12).unwrap_or(0))))
        })
        .collect()
}

/// A whole drive worth showing: not a loop, RAM, compressed swap,
/// optical or device-mapper node.
fn is_drive(name: &str) -> bool {
    !["loop", "ram", "zram", "dm-", "sr", "md", "fd"].iter().any(|p| name.starts_with(p))
}

/// The whole drive a block device lives on: itself, the drive a partition
/// is on, or for a device-mapper node (LVM, LUKS) the drive under it.
fn drive_of(root: &Root, dev: &str, depth: u8) -> Option<String> {
    if depth > 4 {
        return None;
    }
    if dev.starts_with("dm-") {
        let slave = root.names(&format!("sys/block/{dev}/slaves")).into_iter().next()?;
        return drive_of(root, &slave, depth + 1);
    }
    if root.path(&format!("sys/block/{dev}")).exists() {
        return Some(dev.to_string());
    }
    // A partition: /sys/class/block/<part> points at …/<drive>/<part>.
    let link = std::fs::read_link(root.path(&format!("sys/class/block/{dev}"))).ok()?;
    let parent = link.parent()?.file_name()?.to_string_lossy().into_owned();
    root.path(&format!("sys/block/{parent}")).exists().then_some(parent)
}

/// `/dev/mapper/ubuntu--vg-ubuntu--lv` → `dm-0`; `/dev/nvme0n1p2` → `nvme0n1p2`.
fn kernel_name(root: &Root, dev: &str) -> Option<String> {
    let path = root.path(dev);
    let real = std::fs::canonicalize(&path).unwrap_or(path);
    Some(real.file_name()?.to_string_lossy().into_owned())
}

/// Bytes the user can fill and bytes free for the user, as `df` counts
/// them, of the file system mounted at `path`: the blocks kept for root
/// (5 % of an ext4 by default) are in neither, so an empty drive reads
/// 1 % full as in `df`, not 5 %.
fn space(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // Safety: a valid C string and a zeroed statvfs to fill.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let (blocks, free, avail, unit) = (st.f_blocks as u64, st.f_bfree as u64, st.f_bavail as u64, st.f_frsize as u64);
    Some(user_space(blocks, free, avail, unit))
}

/// (what the user can fill, what is free for the user) from statvfs' counts.
fn user_space(blocks: u64, free: u64, avail: u64, unit: u64) -> (u64, u64) {
    let reserved = free.saturating_sub(avail);
    (blocks.saturating_sub(reserved) * unit, avail * unit)
}

/// `/proc/self/mounts`' escapes: `\040` is a space.
fn unescape(s: &str) -> String {
    s.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\")
}

impl Disks {
    pub fn sample(&mut self, root: &Root, at: Instant) -> Vec<Drive> {
        let stats = root.text("proc/diskstats").map(|t| parse_diskstats(&t)).unwrap_or_default();
        let mut drives: Vec<Drive> = root
            .names("sys/block")
            .into_iter()
            .filter(|n| is_drive(n))
            .map(|name| {
                let b = |f: &str| root.number::<u64>(&format!("sys/block/{name}/{f}"));
                let kind = if name.starts_with("nvme") {
                    DriveKind::Nvme
                } else if b("removable") == Some(1) {
                    DriveKind::Usb
                } else if b("queue/rotational") == Some(1) {
                    DriveKind::Hdd
                } else {
                    DriveKind::Ssd
                };
                let model = root.line(&format!("sys/block/{name}/device/model")).unwrap_or_default();
                let (mut read, mut write, mut busy) = (0.0, 0.0, 0.0);
                if let Some(&(r, w, ms)) = stats.get(&name) {
                    let now = Counters { read: r, write: w, busy_ms: ms, at };
                    if let Some(prev) = self.last.insert(name.clone(), now) {
                        let secs = at.duration_since(prev.at).as_secs_f64();
                        if secs > 0.05 {
                            read = r.saturating_sub(prev.read) as f64 * 512.0 / secs;
                            write = w.saturating_sub(prev.write) as f64 * 512.0 / secs;
                            busy = (ms.saturating_sub(prev.busy_ms) as f64 / (secs * 1000.0)).clamp(0.0, 1.0) as f32;
                        }
                    }
                }
                Drive { size: b("size").unwrap_or(0) * 512, name, model, kind, mounts: Vec::new(), read, write, busy }
            })
            .filter(|d| d.size > 0)
            .collect();
        let mut seen = std::collections::HashSet::new();
        for line in root.text("proc/self/mounts").unwrap_or_default().lines() {
            let mut w = line.split_whitespace();
            let (Some(dev), Some(path), Some(fs), opts) = (w.next(), w.next(), w.next(), w.next().unwrap_or("")) else { continue };
            // A bind mount or a second subvolume shows the same space twice.
            if !dev.starts_with("/dev/") || !seen.insert(dev.to_string()) {
                continue;
            }
            let Some(drive) = kernel_name(root, dev).and_then(|k| drive_of(root, &k, 0)) else { continue };
            let Some(d) = drives.iter_mut().find(|d| d.name == drive) else { continue };
            let path = unescape(path);
            let Some((total, free)) = space(&root.path(&path)) else { continue };
            let read_only = opts.split(',').any(|o| o == "ro");
            d.mounts.push(Mount { path, fs: fs.to_string(), total, free, read_only });
        }
        for d in &mut drives {
            d.mounts.sort_by_key(|m| std::cmp::Reverse(m.total));
        }
        drives
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::fake::Fake;
    use std::time::Duration;

    #[test]
    fn diskstats_fields() {
        let s = parse_diskstats(" 259       0 nvme0n1 3052899 0 189579542 0 4107267 0 718803322 0 0 1000 0\n   7 0 loop0 1 2 3\n");
        assert_eq!(s["nvme0n1"], (189579542, 718803322, 1000));
        assert!(!s.contains_key("loop0"), "a short line is skipped");
    }

    #[test]
    fn controller_of_an_nvme_namespace() {
        let d = |name: &str| Drive { name: name.into(), model: String::new(), kind: DriveKind::Nvme, size: 1, mounts: vec![], read: 0.0, write: 0.0, busy: 0.0 };
        assert_eq!(d("nvme0n1").controller(), "nvme0");
        assert_eq!(d("nvme12n3").controller(), "nvme12");
        assert_eq!(d("sda").controller(), "sda");
    }

    #[test]
    fn partitions_and_lvm_count_on_their_drive_and_rates_come_from_two_samples() {
        let f = Fake::new("disks");
        f.file("sys/block/nvme0n1/size", "4000000000\n")
            .file("sys/block/nvme0n1/device/model", "KINGSTON SFYR2S2T0                      \n")
            .file("sys/block/sda/size", "31251759104\n")
            .file("sys/block/sda/queue/rotational", "1\n")
            .file("sys/block/loop0/size", "100\n")
            .file("sys/block/dm-0/size", "100\n")
            .file("sys/block/dm-0/slaves/nvme0n1p3", "")
            .file("devices/nvme0n1/nvme0n1p2/x", "")
            .link("sys/class/block/nvme0n1p2", "../../../devices/nvme0n1/nvme0n1p2")
            .link("sys/class/block/nvme0n1p3", "../../../devices/nvme0n1/nvme0n1p3")
            .link("sys/class/block/sda1", "../../../devices/sda/sda1")
            .file("dev/dm-0", "")
            .link("dev/mapper/ubuntu--vg-ubuntu--lv", "../dm-0")
            .file("dev/sda1", "")
            .file("mnt/root/x", "")
            .file("mnt/boot/x", "")
            .file("srv/storage/x", "")
            .file(
                "proc/self/mounts",
                "/dev/mapper/ubuntu--vg-ubuntu--lv /mnt/root ext4 rw 0 0\n/dev/nvme0n1p2 /mnt/boot ext4 rw 0 0\n/dev/sda1 /srv/storage ext4 ro,relatime 0 0\n/dev/sda1 /srv/storage/again ext4 rw 0 0\ntmpfs /run tmpfs rw 0 0\n",
            )
            .file("proc/diskstats", " 259 0 nvme0n1 1 0 1000 0 1 0 2000 0 0 0 0\n 8 0 sda 1 0 0 0 1 0 0 0 0 0 0\n");
        f.file("dev/nvme0n1p2", "");
        let root = f.root();
        let mut disks = Disks::default();
        let t0 = Instant::now();
        let first = disks.sample(&root, t0);
        let names: Vec<&str> = first.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["nvme0n1", "sda"], "loop and device-mapper nodes are not drives");
        assert_eq!(first[0].model, "KINGSTON SFYR2S2T0");
        assert_eq!((first[0].kind, first[1].kind), (DriveKind::Nvme, DriveKind::Hdd));
        let paths: Vec<&str> = first[0].mounts.iter().map(|m| m.path.as_str()).collect();
        assert!(paths.contains(&"/mnt/root") && paths.contains(&"/mnt/boot"), "the LVM volume and the partition both count on nvme0n1: {paths:?}");
        assert_eq!(first[1].mounts.len(), 1, "a second mount of the same device is not counted twice");
        assert!(first[1].mounts[0].read_only && !first[0].mounts[0].read_only);
        assert_eq!(first[1].writable(), (0, 0), "a read-only mount never fills up");
        assert_eq!(first[0].read, 0.0, "one sample: no rate yet");
        f.file("proc/diskstats", " 259 0 nvme0n1 1 0 3048 0 1 0 2000 0 0 500 0\n 8 0 sda 1 0 0 0 1 0 0 0 0 0 0\n");
        let second = disks.sample(&root, t0 + Duration::from_secs(1));
        assert!((second[0].read - 2048.0 * 512.0).abs() < 1.0);
        assert!((second[0].busy - 0.5).abs() < 1e-3);
    }

    #[test]
    fn roots_reserve_is_neither_used_nor_free() {
        // 100 blocks, 99 free of which 5 kept for root: 1 used of 95.
        let (total, avail) = user_space(100, 99, 94, 4096);
        assert_eq!((total, avail), (95 * 4096, 94 * 4096));
        assert_eq!(user_space(10, 2, 5, 1), (10, 5), "avail above free (some file systems): nothing kept");
    }
}
