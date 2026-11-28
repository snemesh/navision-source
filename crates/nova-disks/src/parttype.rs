// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Known partition types of GPT and MBR tables: their names, and the type a
//! filesystem's partition gets by default.

use crate::model::TableKind;

/// One partition type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartType {
    /// A GPT GUID (lowercase) or an MBR code (`0x83`).
    pub id: &'static str,
    /// An English name; the window translates it.
    pub name: &'static str,
}

pub const LINUX_FS: &str = "0fc63daf-8483-4772-8e79-3d69d8477de4";
pub const LINUX_SWAP: &str = "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f";
pub const EFI_SYSTEM: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
pub const MS_BASIC_DATA: &str = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";

const GPT: &[PartType] = &[
    PartType { id: LINUX_FS, name: "Linux filesystem" },
    PartType { id: LINUX_SWAP, name: "Linux swap" },
    PartType { id: "e6d6d379-f507-44c2-a23c-238f2a3df928", name: "Linux LVM" },
    PartType { id: "a19d880f-05fc-4d3b-a006-743f0f84911e", name: "Linux RAID" },
    PartType { id: "ca7d7ccb-63ed-4c53-861c-1742536059cc", name: "Linux LUKS" },
    PartType { id: "4f68bce3-e8cd-4db1-96e7-fbcaf984b709", name: "Linux root (x86-64)" },
    PartType { id: "933ac7e1-2eb4-4f13-b844-0e14e2aef915", name: "Linux home" },
    PartType { id: "bc13c2ff-59e6-4262-a352-b275fd6f7172", name: "Linux extended boot" },
    PartType { id: EFI_SYSTEM, name: "EFI System" },
    PartType { id: "21686148-6449-6e6f-744e-656564454649", name: "BIOS boot" },
    PartType { id: MS_BASIC_DATA, name: "Microsoft basic data" },
    PartType { id: "e3c9e316-0b5c-4db8-817d-f92df00215ae", name: "Microsoft reserved" },
    PartType { id: "de94bba4-06d1-4d40-a16a-bfd50179d6ac", name: "Windows recovery" },
    PartType { id: "7c3457ef-0000-11aa-aa11-00306543ecac", name: "Apple APFS" },
    PartType { id: "48465300-0000-11aa-aa11-00306543ecac", name: "Apple HFS+" },
    PartType { id: "426f6f74-0000-11aa-aa11-00306543ecac", name: "Apple boot" },
];

const DOS: &[PartType] = &[
    PartType { id: "0x83", name: "Linux" },
    PartType { id: "0x82", name: "Linux swap" },
    PartType { id: "0x8e", name: "Linux LVM" },
    PartType { id: "0xfd", name: "Linux RAID" },
    PartType { id: "0x0c", name: "W95 FAT32 (LBA)" },
    PartType { id: "0x0b", name: "W95 FAT32" },
    PartType { id: "0x0e", name: "W95 FAT16 (LBA)" },
    PartType { id: "0x07", name: "HPFS/NTFS/exFAT" },
    PartType { id: "0xef", name: "EFI System" },
    PartType { id: "0x05", name: "Extended" },
    PartType { id: "0x0f", name: "W95 Extended (LBA)" },
    PartType { id: "0xaf", name: "Apple HFS/HFS+" },
];

/// The types offered for a table.
pub fn known(table: &TableKind) -> &'static [PartType] {
    match table {
        TableKind::Gpt => GPT,
        TableKind::Dos => DOS,
        TableKind::Other(_) => &[],
    }
}

/// The name of type `id`, from either table.
pub fn name(id: &str) -> Option<&'static str> {
    let id = id.to_ascii_lowercase();
    let short = normalize_dos(&id);
    GPT.iter().chain(DOS).find(|t| t.id == id || Some(t.id) == short.as_deref()).map(|t| t.name)
}

/// `0x7` and `0x07` are the same MBR code.
fn normalize_dos(id: &str) -> Option<String> {
    let hex = id.strip_prefix("0x")?;
    let n = u8::from_str_radix(hex, 16).ok()?;
    Some(format!("0x{n:02x}"))
}

/// The type a new partition for filesystem `fs` gets in `table`.
pub fn default_for(table: &TableKind, fs: &str) -> &'static str {
    let windows = matches!(fs, "vfat" | "exfat" | "ntfs");
    match table {
        TableKind::Dos => match fs {
            "vfat" => "0x0c",
            "exfat" | "ntfs" => "0x07",
            "swap" => "0x82",
            _ => "0x83",
        },
        _ if windows => MS_BASIC_DATA,
        _ if fs == "swap" => LINUX_SWAP,
        _ => LINUX_FS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(name("C12A7328-F81F-11D2-BA4B-00A0C93EC93B"), Some("EFI System"));
        assert_eq!(name("7c3457ef-0000-11aa-aa11-00306543ecac"), Some("Apple APFS"));
        assert_eq!(name("0x7"), Some("HPFS/NTFS/exFAT"));
        assert_eq!(name("0x83"), Some("Linux"));
        assert_eq!(name("nonsense"), None);
    }

    #[test]
    fn defaults() {
        assert_eq!(default_for(&TableKind::Gpt, "ext4"), LINUX_FS);
        assert_eq!(default_for(&TableKind::Gpt, "exfat"), MS_BASIC_DATA);
        assert_eq!(default_for(&TableKind::Gpt, "swap"), LINUX_SWAP);
        assert_eq!(default_for(&TableKind::Dos, "vfat"), "0x0c");
        assert_eq!(default_for(&TableKind::Dos, "xfs"), "0x83");
        assert!(known(&TableKind::Gpt).iter().all(|t| t.id == t.id.to_ascii_lowercase()));
        assert!(known(&TableKind::Other("atari".into())).is_empty());
    }
}
