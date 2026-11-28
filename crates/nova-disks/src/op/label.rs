// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The names a volume carries: its filesystem's label — how long each
//! filesystem keeps one and in which units, what it refuses, what it does to
//! the letters — and the GPT partition name; and which filesystems take a
//! new label while mounted. Pure rules: the window shows them while the
//! user types, and [`fn@super::steps`] unmounts for the others.

/// How a name's length is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// UTF-8 bytes: «Данные» takes 12 of ext4's 16.
    Bytes,
    /// UTF-16 code units: letters, and two for an emoji.
    Utf16,
}

/// How long a name may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub max: usize,
    pub unit: Unit,
}

impl Limit {
    /// How much of the limit `name` takes.
    pub fn used(&self, name: &str) -> usize {
        match self.unit {
            Unit::Bytes => name.len(),
            Unit::Utf16 => name.encode_utf16().count(),
        }
    }
}

/// A GPT partition name: 36 UTF-16 code units.
pub const PART_NAME: Limit = Limit { max: 36, unit: Unit::Utf16 };

/// Letters `mkfs.fat` and `fatlabel` refuse in a FAT label.
const FAT_FORBIDDEN: &str = "*?.,;:/\\|+=<>[]\"";

/// The label limit of filesystem `fs` (as udisks names it); `None`: the
/// window offers no label for it.
pub fn limit(fs: &str) -> Option<Limit> {
    let (max, unit) = match fs {
        "ext2" | "ext3" | "ext4" => (16, Unit::Bytes),
        "vfat" => (11, Unit::Bytes),
        "exfat" => (15, Unit::Utf16),
        // NTFS keeps 128; Windows shows 32.
        "ntfs" => (32, Unit::Utf16),
        "btrfs" => (255, Unit::Bytes),
        "xfs" => (12, Unit::Bytes),
        _ => return None,
    };
    Some(Limit { max, unit })
}

/// Whether `fs` takes a new label while mounted. `e2label` writes a mounted
/// ext filesystem's superblock safely; `btrfs filesystem label` wants a
/// mount point rather than the device udisks gives it, `xfs_admin`,
/// `ntfslabel` and `exfatlabel` refuse a mounted filesystem, and `fatlabel`
/// races the kernel's copy of the boot sector — those are unmounted first.
pub fn online(fs: &str) -> bool {
    matches!(fs, "ext2" | "ext3" | "ext4")
}

/// The label as filesystem `fs` keeps it: FAT labels in capitals, as
/// `mkfs.fat` and Windows write them.
pub fn normalize(fs: &str, label: &str) -> String {
    let label = label.trim();
    if fs == "vfat" { label.to_ascii_uppercase() } else { label.to_string() }
}

/// What is wrong with a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Longer than the limit: how much it takes.
    TooLong { used: usize, limit: Limit },
    /// FAT keeps only plain Latin letters, digits and a few signs.
    NotAscii(char),
    /// FAT refuses this sign.
    Forbidden(char),
    /// A control character (a pasted tab, a newline).
    Control(char),
}

/// Whether `label` (as typed) fits filesystem `fs`. An empty label is
/// fine: it clears the label.
pub fn check(fs: &str, label: &str) -> Result<(), Problem> {
    let Some(limit) = limit(fs) else { return Ok(()) };
    let label = normalize(fs, label);
    if let Some(c) = label.chars().find(|c| c.is_control()) {
        return Err(Problem::Control(c));
    }
    if fs == "vfat" {
        if let Some(c) = label.chars().find(|c| !c.is_ascii()) {
            return Err(Problem::NotAscii(c));
        }
        if let Some(c) = label.chars().find(|c| FAT_FORBIDDEN.contains(*c)) {
            return Err(Problem::Forbidden(c));
        }
    }
    fits(&label, limit)
}

/// Whether a GPT partition name fits.
pub fn check_part_name(name: &str) -> Result<(), Problem> {
    let name = name.trim();
    if let Some(c) = name.chars().find(|c| c.is_control()) {
        return Err(Problem::Control(c));
    }
    fits(name, PART_NAME)
}

fn fits(name: &str, limit: Limit) -> Result<(), Problem> {
    let used = limit.used(name);
    if used > limit.max { Err(Problem::TooLong { used, limit }) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_count_in_their_units() {
        let ext = limit("ext4").unwrap();
        assert_eq!((ext.used("Данные"), ext.used("Data")), (12, 4));
        assert_eq!(check("ext4", "Данные"), Ok(()));
        assert_eq!(check("ext4", "Резервные"), Err(Problem::TooLong { used: 18, limit: ext }), "nine Cyrillic letters are 18 bytes");
        assert_eq!(check("exfat", "Резервные копии"), Ok(()), "exFAT counts letters: 15");
        assert!(check("exfat", "Резервные копии!").is_err());
        assert_eq!(check("ntfs", &"я".repeat(32)), Ok(()));
        assert_eq!(check("xfs", "thirteen-char"), Err(Problem::TooLong { used: 13, limit: Limit { max: 12, unit: Unit::Bytes } }));
        assert_eq!(check("btrfs", &"x".repeat(255)), Ok(()));
        assert_eq!(limit("apfs"), None);
        assert_eq!(check("apfs", "anything"), Ok(()), "no label offered, nothing to refuse");
    }

    #[test]
    fn fat_labels_are_capitals_of_plain_letters() {
        assert_eq!(normalize("vfat", " backup 1 "), "BACKUP 1");
        assert_eq!(normalize("ext4", " Backup "), "Backup");
        assert_eq!(check("vfat", "backup2026"), Ok(()));
        assert_eq!(check("vfat", "Фото"), Err(Problem::NotAscii('Ф')));
        assert_eq!(check("vfat", "A.B"), Err(Problem::Forbidden('.')));
        assert!(check("vfat", "TWELVE CHARS").is_err());
        assert_eq!(check("ext4", "a\tb"), Err(Problem::Control('\t')));
    }

    #[test]
    fn partition_names_and_online_labels() {
        assert_eq!(check_part_name(&"й".repeat(36)), Ok(()));
        assert_eq!(check_part_name(&"й".repeat(37)), Err(Problem::TooLong { used: 37, limit: PART_NAME }));
        assert_eq!(check_part_name("😀".repeat(18).as_str()), Ok(()), "an emoji takes two units");
        assert!(check_part_name("😀".repeat(19).as_str()).is_err());
        assert!(online("ext4") && !online("btrfs") && !online("xfs") && !online("vfat"));
    }
}
