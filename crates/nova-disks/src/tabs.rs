// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! /etc/fstab and /etc/crypttab as far as names go: the entries that find
//! their device by a filesystem label or a GPT partition name (`LABEL=`,
//! `PARTLABEL=`, `/dev/disk/by-label/…`, `/dev/disk/by-partlabel/…`). A
//! rename of such a volume would leave the entry pointing at nothing — and
//! the boot waiting for it — so the window refuses it and says which line
//! to change. Parsing is pure; [`Tabs::read`] reads the files and blocks.

use crate::op::Op;
use crate::model::Snapshot;

/// How an entry names its device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Label,
    PartLabel,
}

/// An entry that names its device by a label or a partition name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `/etc/fstab` or `/etc/crypttab`.
    pub file: &'static str,
    pub by: By,
    /// The label or partition name it looks for.
    pub name: String,
    /// What it is for: the mount point (fstab) or the mapping's name (crypttab).
    pub target: String,
}

/// The entries of both files that name devices by label.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tabs {
    pub entries: Vec<Entry>,
}

pub const FSTAB: &str = "/etc/fstab";
pub const CRYPTTAB: &str = "/etc/crypttab";

/// fstab's octal escapes (`\040` for a space) and udev's (`\x20`).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let oct = b.get(i + 1..i + 4).filter(|d| d.iter().all(|c| (b'0'..=b'7').contains(c)));
        let hex = b.get(i + 2..i + 4).filter(|d| b.get(i + 1) == Some(&b'x') && d.iter().all(u8::is_ascii_hexdigit));
        match (b[i], oct, hex) {
            (b'\\', Some(d), _) => {
                out.push(d.iter().fold(0u32, |n, c| n * 8 + u32::from(c - b'0')) as u8);
                i += 4;
            }
            (b'\\', _, Some(d)) => {
                out.push(u8::from_str_radix(std::str::from_utf8(d).unwrap_or("0"), 16).unwrap_or(0));
                i += 4;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What a device field names, if it names a label.
fn spec(field: &str) -> Option<(By, String)> {
    let unquote = |v: &str| v.trim_matches('"').to_string();
    if let Some(v) = field.strip_prefix("LABEL=") {
        return Some((By::Label, unescape(&unquote(v))));
    }
    if let Some(v) = field.strip_prefix("PARTLABEL=") {
        return Some((By::PartLabel, unescape(&unquote(v))));
    }
    if let Some(v) = field.strip_prefix("/dev/disk/by-label/") {
        return Some((By::Label, unescape(v)));
    }
    field.strip_prefix("/dev/disk/by-partlabel/").map(|v| (By::PartLabel, unescape(v)))
}

/// The fields of each line that is not blank or a comment.
fn lines(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| l.split_whitespace().collect())
}

impl Tabs {
    /// From the two files' text.
    pub fn parse(fstab: &str, crypttab: &str) -> Tabs {
        let mut entries = Vec::new();
        for f in lines(fstab) {
            if let (Some((by, name)), Some(target)) = (f.first().and_then(|d| spec(d)), f.get(1)) {
                entries.push(Entry { file: FSTAB, by, name, target: unescape(target) });
            }
        }
        for f in lines(crypttab) {
            if let (Some(target), Some((by, name))) = (f.first(), f.get(1).and_then(|d| spec(d))) {
                entries.push(Entry { file: CRYPTTAB, by, name, target: target.to_string() });
            }
        }
        Tabs { entries }
    }

    /// The files as they are now; a missing file has no entries. Blocks.
    pub fn read() -> Tabs {
        let text = |p| std::fs::read_to_string(p).unwrap_or_default();
        Tabs::parse(&text(FSTAB), &text(CRYPTTAB))
    }

    /// The entry looking for this label or partition name, if any.
    pub fn find(&self, by: By, name: &str) -> Option<&Entry> {
        (!name.is_empty()).then(|| self.entries.iter().find(|e| e.by == by && e.name == name)).flatten()
    }

    /// The entry a rename would strand — one that finds the volume by its
    /// present name — or mislead, one that looks for the new name (it
    /// would find this volume instead of its own). `None`: safe.
    pub fn blocks(&self, op: &Op, snap: &Snapshot) -> Option<&Entry> {
        let (by, now, new) = match op {
            Op::SetLabel { volume, label } => {
                let v = snap.volume(volume)?;
                let v = v.cleartext().and_then(|c| snap.volume(c)).unwrap_or(v);
                (By::Label, v.label.as_str(), label.as_str())
            }
            Op::SetPartitionName { volume, name } => (By::PartLabel, snap.volume(volume)?.partition.as_ref()?.name.as_str(), name.as_str()),
            _ => return None,
        };
        if now == new {
            return None;
        }
        self.find(by, now).or_else(|| self.find(by, new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::server;

    const FSTAB_TEXT: &str = "# /etc/fstab\n\
        /dev/disk/by-uuid/04400529 /boot ext4 defaults 0 1\n\
        LABEL=ServerData /srv/storage ext4 defaults,nofail 0 2\n\
        PARTLABEL=\"EFI\\040System\\040Partition\" /mnt/mac vfat noauto 0 0\n\
        /dev/disk/by-label/Photo\\x20Archive /srv/photo ext4 defaults 0 2\n\
        UUID=0a1b2c3d /srv/ssd ext4 defaults 0 2\n\
        \n";
    const CRYPTTAB_TEXT: &str = "# <name> <device> <key> <options>\nsecret LABEL=Vault none luks\nother UUID=1234 none luks\n";

    #[test]
    fn label_entries_are_found_and_the_rest_ignored() {
        let t = Tabs::parse(FSTAB_TEXT, CRYPTTAB_TEXT);
        assert_eq!(t.entries.len(), 4);
        assert_eq!(t.find(By::Label, "ServerData").map(|e| (e.file, e.target.as_str())), Some((FSTAB, "/srv/storage")));
        assert_eq!(t.find(By::PartLabel, "EFI System Partition").map(|e| e.target.as_str()), Some("/mnt/mac"));
        assert_eq!(t.find(By::Label, "Photo Archive").map(|e| e.target.as_str()), Some("/srv/photo"));
        assert_eq!(t.find(By::Label, "Vault").map(|e| (e.file, e.target.as_str())), Some((CRYPTTAB, "secret")));
        assert!(t.find(By::Label, "").is_none());
        assert_eq!(Tabs::parse("", ""), Tabs::default());
    }

    #[test]
    fn renames_that_would_strand_or_mislead_an_entry() {
        let s = server();
        let t = Tabs::parse(FSTAB_TEXT, CRYPTTAB_TEXT);
        let sda1 = s.drives[1].volumes[0].id.clone();
        let relabel = |label: &str| Op::SetLabel { volume: sda1.clone(), label: label.into() };
        assert_eq!(t.blocks(&relabel("Archive"), &s).map(|e| e.target.as_str()), Some("/srv/storage"), "fstab finds it by its label");
        assert!(t.blocks(&relabel("ServerData"), &s).is_none(), "no change");
        let efi = s.drives[2].volumes[0].id.clone();
        assert!(t.blocks(&Op::SetPartitionName { volume: efi.clone(), name: "Boot".into() }, &s).is_some());
        let apfs = s.drives[2].volumes[1].id.clone();
        assert!(t.blocks(&Op::SetLabel { volume: apfs.clone(), label: "Mac".into() }, &s).is_none());
        assert!(t.blocks(&Op::SetLabel { volume: apfs, label: "Photo Archive".into() }, &s).is_some(), "the new name is another entry's");
        let uuids = Tabs::parse("UUID=4345a394 /srv/storage ext4 defaults 0 2\n", "");
        assert!(uuids.blocks(&relabel("Archive"), &s).is_none(), "by UUID a label is free to change");
    }

    #[test]
    fn escapes() {
        assert_eq!(unescape("a\\040b\\x2Fc\\"), "a b/c\\");
    }
}
