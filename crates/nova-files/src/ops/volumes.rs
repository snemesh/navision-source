// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Disks mounted for the user, as Finder lists them under «Места»: what
//! udisks mounts (`/run/media/$USER/…`, `/media/$USER/…`), what was
//! mounted by hand in `/media` and `/mnt`, and every other disk of files
//! mounted anywhere (`/srv/storage`, `/data`) but the system's own — the
//! disk of `/`, `/boot`, `/home` and the folders of the system. Read from
//! the mount table and named by their labels; the folders sticks appear
//! in are watched, so a stick plugged in shows up.

use super::info::user_name;
use super::trash::unescape_mount;
use std::path::{Path, PathBuf};

/// A mounted disk: its name (the folder it is mounted on, its label for
/// udisks) and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub name: String,
    pub path: PathBuf,
    /// Mounted by udisks for the user: a stick or card, not a fixed disk.
    pub removable: bool,
}

/// File systems that are not disks of files.
const NOT_DISKS: [&str; 9] = ["proc", "sysfs", "devtmpfs", "devpts", "cgroup", "cgroup2", "binfmt_misc", "nsfs", "fusectl"];

/// The disks mounted now. Blocks (the mount table, the user database):
/// call it from a worker.
/// `NOVA_FILES_MOUNTINFO` names another mount table: a test's window
/// that must show the same disks on every machine (the prints) gives an
/// empty one.
pub fn volumes() -> Vec<Volume> {
    let table = std::env::var_os("NOVA_FILES_MOUNTINFO").map_or_else(|| PathBuf::from("/proc/self/mountinfo"), PathBuf::from);
    let mountinfo = std::fs::read_to_string(table).unwrap_or_default();
    volumes_in(&mountinfo, &this_user(), &labels())
}

/// The file systems' labels by their device (`/dev/sda1`), from
/// `/dev/disk/by-label`: blocks, call it from a worker.
fn labels() -> Vec<(PathBuf, String)> {
    let Ok(dir) = std::fs::read_dir("/dev/disk/by-label") else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| {
            let dev = std::fs::canonicalize(e.path()).ok()?;
            Some((dev, unescape_label(&e.file_name().to_string_lossy())))
        })
        .collect()
}

/// A name of `/dev/disk/by-label`, udev's `\x20` escapes undone.
fn unescape_label(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 2..i + 4).filter(|_| b[i] == b'\\' && b.get(i + 1) == Some(&b'x'));
        match hex.and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(c) => {
                out.push(c);
                i += 4;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Folders a disk mounted in is not a disk of files of its own: those of
/// the system (its boot, its packages, its containers), and `/media` and
/// `/mnt`, whose disks have their rules above (one inside a stick is not a row).
const SYSTEM: [&str; 14] = ["/boot", "/efi", "/home", "/snap", "/usr", "/var", "/opt", "/proc", "/sys", "/dev", "/run", "/tmp", "/media", "/mnt"];

/// A disk of files of its own, mounted outside the folders of the system:
/// a block device's file system mounted whole (not a folder of it bound
/// elsewhere), not the disk of `/`.
fn data_disk(at: &Path, source: &str, kind: &str, root_in_fs: &str, dev: &str, root_dev: Option<&str>) -> bool {
    source.starts_with("/dev/")
        && kind != "squashfs"
        && root_in_fs == "/"
        && root_dev != Some(dev)
        && at != Path::new("/")
        && !SYSTEM.iter().any(|s| at.starts_with(s))
}

/// The folders disks appear in, as far as they exist: watching them shows
/// a disk mounted or taken away. A user's folder that is not there yet
/// (nothing mounted since boot) is looked for in its parent.
pub fn media_roots() -> Vec<PathBuf> {
    let user = this_user();
    let mut roots = Vec::new();
    for dir in [Path::new("/run/media").join(&user), Path::new("/media").join(&user), PathBuf::from("/mnt")] {
        let found = if dir.is_dir() { Some(dir) } else { dir.parent().filter(|p| p.is_dir() && *p != Path::new("/")).map(Path::to_path_buf) };
        if let Some(d) = found.filter(|d| !roots.contains(d)) {
            roots.push(d);
        }
    }
    roots
}

fn this_user() -> String {
    // Safety: geteuid has no preconditions.
    user_name(unsafe { libc::geteuid() }).or_else(|| std::env::var("USER").ok()).unwrap_or_default()
}

/// The disks in `mountinfo` (the text of /proc/self/mountinfo) for `user`,
/// by name.
/// `labels`: file systems' labels by device, for the disks found by
/// [`data_disk`] (a stick's folder is named by its label already).
pub(super) fn volumes_in(mountinfo: &str, user: &str, labels: &[(PathBuf, String)]) -> Vec<Volume> {
    let udisks = [Path::new("/run/media").join(user), Path::new("/media").join(user)];
    /// Field `n` of a line, and field `n` after its ` - `.
    fn field(line: &str, n: usize) -> &str {
        line.split(' ').nth(n).unwrap_or("")
    }
    fn tail(line: &str, n: usize) -> &str {
        line.split(" - ").nth(1).and_then(|r| r.split(' ').nth(n)).unwrap_or("")
    }
    let root_dev = mountinfo.lines().rfind(|l| field(l, 4) == "/").map(|l| field(l, 2));
    let mut out: Vec<(Volume, &str)> = Vec::new();
    for line in mountinfo.lines() {
        let at = unescape_mount(field(line, 4));
        let (kind, source, dev) = (tail(line, 0), tail(line, 1), field(line, 2));
        if NOT_DISKS.contains(&kind) {
            continue;
        }
        let Some(parent) = at.parent() else { continue };
        let removable = !user.is_empty() && udisks.iter().any(|u| u == parent);
        let by_hand = parent == Path::new("/media") && at.file_name().is_some_and(|n| n != user) || parent == Path::new("/mnt") || at == Path::new("/mnt");
        let data = !(removable || by_hand) && data_disk(&at, source, kind, field(line, 3), dev, root_dev);
        if !(removable || by_hand || data) {
            continue;
        }
        let label = labels.iter().find(|(d, _)| data && *d == unescape_mount(source)).map(|(_, l)| l.clone());
        let Some(name) = label.or_else(|| at.file_name().map(|n| n.to_string_lossy().into_owned())) else { continue };
        // Mounted again on the same folder: the last one is what shows.
        out.retain(|(v, _)| v.path != at);
        // A disk of files mounted on two folders is one row: the first.
        if data && out.iter().any(|(_, d)| *d == dev) {
            continue;
        }
        out.push((Volume { name, path: at, removable }, dev));
    }
    let mut out: Vec<Volume> = out.into_iter().map(|(v, _)| v).collect();
    out.sort_by(|a, b| super::natural_cmp(&a.name, &b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_sticks_and_disks_mounted_by_hand() {
        let mi = "22 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
                  23 22 0:5 / /proc rw - proc proc rw\n\
                  30 22 8:17 / /media/developer/USB\\040STICK rw - vfat /dev/sdb1 rw\n\
                  31 22 8:33 / /run/media/developer/CARD rw - exfat /dev/sdc1 rw\n\
                  32 22 8:49 / /run/media/other/THEIRS rw - vfat /dev/sdd1 rw\n\
                  33 22 8:65 / /mnt/backup rw - ext4 /dev/sde1 rw\n\
                  34 22 8:81 / /media/archive rw - ext4 /dev/sdf1 rw\n\
                  35 22 8:97 / /home rw - ext4 /dev/sdg1 rw\n\
                  36 30 8:113 / /media/developer/USB\\040STICK/inner rw - ext4 /dev/sdh1 rw\n\
                  37 22 0:40 / /mnt/x rw - sysfs sysfs rw\n";
        let v = volumes_in(mi, "developer", &[]);
        let names: Vec<(&str, bool)> = v.iter().map(|v| (v.name.as_str(), v.removable)).collect();
        assert_eq!(names, [("archive", false), ("backup", false), ("CARD", true), ("USB STICK", true)]);
        assert_eq!(v[3].path, PathBuf::from("/media/developer/USB STICK"));
    }

    #[test]
    fn a_disk_mounted_twice_is_one_row_and_nothing_is_none() {
        let mi = "30 22 8:17 / /mnt rw - ext4 /dev/sdb1 rw\n\
                  31 30 8:17 / /mnt rw - ext4 /dev/sdb1 rw\n";
        assert_eq!(volumes_in(mi, "me", &[]), [Volume { name: "mnt".into(), path: "/mnt".into(), removable: false }]);
        assert!(volumes_in("", "me", &[]).is_empty());
        assert!(volumes_in("22 1 8:1 / / rw - ext4 /dev/sda1 rw\n", "", &[]).is_empty());
    }

    #[test]
    fn every_disk_of_files_but_the_systems_by_its_label() {
        // This machine's table: the system on LVM with /boot and its EFI,
        // three data disks under /srv, one of them also bound at /tmp and
        // into incus' folders, a snap, a /home of its own.
        let mi = "48 1 252:0 / / rw - ext4 /dev/mapper/ubuntu--vg-ubuntu--lv rw\n\
                  55 48 259:2 / /boot rw - ext4 /dev/nvme1n1p2 rw\n\
                  123 55 259:1 / /boot/efi rw - vfat /dev/nvme1n1p1 rw\n\
                  60 48 7:0 / /snap/core24/1643 ro - squashfs /dev/loop0 ro\n\
                  61 48 259:9 / /home rw - ext4 /dev/nvme2n1p1 rw\n\
                  114 48 259:5 / /srv/nvme rw - ext4 /dev/nvme0n1p1 rw\n\
                  117 48 8:17 / /srv/ssd rw - ext4 /dev/sdb1 rw\n\
                  120 48 8:1 / /srv/storage rw - ext4 /dev/sda1 rw\n\
                  126 48 8:17 /tmp /tmp rw - ext4 /dev/sdb1 rw\n\
                  403 48 259:5 /nova-ci /var/lib/incus/storage-pools/nova-ci rw - ext4 /dev/nvme0n1p1 rw\n\
                  404 48 259:5 / /data/again rw - ext4 /dev/nvme0n1p1 rw\n\
                  405 48 252:0 / /srv/rootagain rw - ext4 /dev/mapper/ubuntu--vg-ubuntu--lv rw\n\
                  406 48 0:50 / /srv/share rw - nfs4 nas:/share rw\n";
        let labels = [(PathBuf::from("/dev/sda1"), "ServerData".to_owned()), (PathBuf::from("/dev/sdb1"), "ssd".to_owned())];
        let v = volumes_in(mi, "demo", &labels);
        let rows: Vec<(&str, &str)> = v.iter().map(|v| (v.name.as_str(), v.path.to_str().unwrap())).collect();
        assert_eq!(rows, [("nvme", "/srv/nvme"), ("ServerData", "/srv/storage"), ("ssd", "/srv/ssd")]);
        assert!(v.iter().all(|v| !v.removable));
    }

    #[test]
    fn labels_have_udevs_escapes_undone() {
        assert_eq!(unescape_label("Photo\\x20Archive"), "Photo Archive");
        assert_eq!(unescape_label("plain"), "plain");
        assert_eq!(unescape_label("odd\\x"), "odd\\x");
    }
}
