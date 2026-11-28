// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window says in Russian: the title, filesystem and bus names,
//! job titles and why an operation failed.

use nova_disks::{Connection, Drive, OpError, Rotation, TableKind};

/// «1 диск», «2 диска», «5 дисков».
const DISKS: [&str; 3] = ["диск", "диска", "дисков"];

/// The window's title: «4 диска · 20,2 ТБ».
pub fn title(drives: &[Drive]) -> String {
    let n = drives.len();
    if n == 0 {
        return "нет дисков".into();
    }
    let total: u64 = drives.iter().map(|d| d.size).sum();
    format!("{n} {} · {}", nova_words::plural(n, DISKS), nova_words::size(total))
}

/// A filesystem (or what a volume holds) as people know it.
pub fn fs_name(kind: &str) -> String {
    match kind {
        "ext2" | "ext3" | "ext4" | "f2fs" | "nilfs2" | "udf" | "swap" => kind.into(),
        "vfat" => "FAT32".into(),
        "exfat" => "exFAT".into(),
        "ntfs" => "NTFS".into(),
        "apfs" => "APFS".into(),
        "hfsplus" => "HFS+".into(),
        "xfs" => "XFS".into(),
        "btrfs" => "Btrfs".into(),
        "lvm" => "LVM".into(),
        "luks" => "LUKS".into(),
        "squashfs" => "SquashFS".into(),
        "iso9660" => "ISO 9660".into(),
        "" => "пусто".into(),
        other => other.to_uppercase(),
    }
}

/// How a drive is attached, in full: «NVMe», «SATA SSD», «SATA · 7200 об/мин».
pub fn bus(d: &Drive) -> String {
    match (d.connection, d.rotation) {
        (Connection::Nvme, _) => "NVMe".into(),
        (Connection::Sata, Rotation::Solid) => "SATA SSD".into(),
        (Connection::Sata, Rotation::Spinning(Some(rpm))) => format!("SATA · {rpm} об/мин"),
        (Connection::Sata, Rotation::Spinning(None)) => "SATA".into(),
        (Connection::Usb, _) => "USB".into(),
        (Connection::Card, _) => "Карта памяти".into(),
        (Connection::Other, _) => String::new(),
    }
}

/// The first part of [`bus`]: «SATA» for a spinning SATA disk.
pub fn bus_short(d: &Drive) -> String {
    let b = bus(d);
    b.split(" ·").next().unwrap_or_default().to_string()
}

/// A partition table's name; «Нет» without one.
pub fn table(t: Option<&TableKind>) -> String {
    match t {
        Some(TableKind::Gpt) => "GPT".into(),
        Some(TableKind::Dos) => "MBR".into(),
        Some(TableKind::Other(s)) => s.to_uppercase(),
        None => "Нет".into(),
    }
}

/// Why the drive's health is not shown, as the pill, the tile's value and
/// its small print say it.
pub struct NoSmart {
    pub pill: &'static str,
    pub value: &'static str,
    pub small: &'static str,
}

/// The words for a drive whose SMART is not read (`Smart::Read` has its own).
pub fn no_smart(smart: nova_disks::Smart) -> NoSmart {
    use nova_disks::Smart;
    match smart {
        Smart::Unsupported => NoSmart {
            pill: "SMART не виден",
            value: "Не виден",
            small: "Диск ни при чём: udev этой системы не сообщает udisks о его SMART. NovaOS ставит правило, которое это исправляет.",
        },
        Smart::Disabled => NoSmart { pill: "SMART выключен", value: "Выключен", small: "SMART выключен в самом диске." },
        Smart::NotRead => NoSmart { pill: "SMART не считан", value: "Не считан", small: "udisks ещё не читал SMART этого диска." },
        Smart::Absent | Smart::Read => NoSmart { pill: "Нет SMART", value: "Нет данных", small: "Подключение диска (USB-переходник, кардридер) не передаёт SMART." },
    }
}

/// The last SMART self-test as udisks reports it (ATA's and NVMe's
/// `SmartSelftestStatus`), in words.
pub fn self_test(status: &str, remaining: Option<u8>) -> String {
    match status {
        "" => "не запускался".into(),
        "success" => "успешно".into(),
        "inprogress" => match remaining {
            Some(left) => format!("идёт, осталось {left}%"),
            None => "идёт".into(),
        },
        "aborted" | "interrupted" | "ctrl_reset" | "ns_removed" | "aborted_format" | "aborted_unknown" | "aborted_sanitize" => "прерван".into(),
        "error_read" => "не пройден: ошибка чтения".into(),
        "error_electrical" => "не пройден: электроника".into(),
        "error_servo" => "не пройден: механика".into(),
        "error_handling" => "не пройден: повреждение".into(),
        _ => "не пройден".into(),
    }
}

/// What a running job is doing, from udisks's operation name.
pub fn job(operation: &str) -> &'static str {
    match operation {
        "format-erase" => "Затирание нулями",
        "format-mkfs" => "Форматирование",
        "partition-create" => "Создание раздела",
        "partition-delete" => "Удаление раздела",
        "filesystem-check" => "Проверка",
        "filesystem-repair" => "Исправление",
        "filesystem-resize" | "partition-resize" => "Изменение размера",
        "filesystem-mount" => "Монтирование",
        "filesystem-unmount" => "Отмонтирование",
        "ata-smart-selftest" => "Самотест SMART",
        "nvme-selftest" => "Самотест",
        "encrypted-unlock" => "Разблокировка",
        "image-create" => "Создание образа",
        "image-restore" => "Восстановление из образа",
        _ => "Операция",
    }
}

/// Why an operation failed, in words a user can act on.
pub fn error(e: &OpError) -> String {
    match e {
        OpError::NeedsAuthentication(_) => "Нужен агент паролей NovaOS: без него система не может спросить пароль".into(),
        OpError::NotAuthorized(_) => "Системе не разрешено это действие".into(),
        OpError::Dismissed => "Пароль не введён: действие отменено".into(),
        OpError::WrongPassphrase => "Неверный пароль тома".into(),
        OpError::Busy(_) => "Том занят: закройте программы, которые им пользуются".into(),
        OpError::Cancelled => "Отменено".into(),
        OpError::AlreadyMounted => "Том уже смонтирован".into(),
        OpError::NotMounted => "Том уже отмонтирован".into(),
        OpError::NotSupported(m) => format!("Не поддерживается: {m}"),
        OpError::NotFound(_) => "Устройство пропало: его отключили?".into(),
        OpError::Invalid(m) => format!("Так нельзя: {m}"),
        OpError::Unavailable(_) => "Служба дисков udisks2 не отвечает".into(),
        OpError::Failed(m) => format!("Не удалось: {m}"),
        OpError::Image(e) => crate::image_words::error(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_smart_says_whose_fault_it_is() {
        use nova_disks::Smart;
        assert!(no_smart(Smart::Unsupported).small.starts_with("Диск ни при чём: udev"));
        assert_eq!(no_smart(Smart::NotRead).pill, "SMART не считан");
        assert!(no_smart(Smart::Absent).small.contains("USB"));
    }

    #[test]
    fn self_tests_read_in_russian() {
        assert_eq!(self_test("", None), "не запускался");
        assert_eq!(self_test("inprogress", Some(40)), "идёт, осталось 40%");
        assert_eq!(self_test("inprogress", None), "идёт");
        assert_eq!(self_test("aborted", None), "прерван");
        assert_eq!(self_test("error_read", None), "не пройден: ошибка чтения");
        assert_eq!(self_test("known_seg_fail", None), "не пройден", "an NVMe failure");
    }


    #[test]
    fn counts_agree_with_their_nouns() {
        let d = |size| Drive { size, ..Drive::default() };
        assert_eq!(title(&[d(2_048_408_248_320), d(16_000_900_661_248), d(120_034_123_776), d(2_000_398_934_016)]), "4 диска · 20,2 ТБ");
        assert_eq!(title(&[]), "нет дисков");
    }

    #[test]
    fn buses_and_tables() {
        let d = |connection, rotation| Drive { connection, rotation, ..Drive::default() };
        assert_eq!(bus(&d(Connection::Sata, Rotation::Spinning(Some(7200)))), "SATA · 7200 об/мин");
        assert_eq!(bus_short(&d(Connection::Sata, Rotation::Spinning(Some(7200)))), "SATA");
        assert_eq!(bus(&d(Connection::Sata, Rotation::Solid)), "SATA SSD");
        assert_eq!(bus(&d(Connection::Nvme, Rotation::Solid)), "NVMe");
        assert_eq!((table(Some(&TableKind::Dos)), table(None)), ("MBR".into(), "Нет".into()));
        assert_eq!((fs_name("vfat"), fs_name("ext4"), fs_name("lvm")), ("FAT32".into(), "ext4".into(), "LVM".into()));
    }

    #[test]
    fn errors_say_what_to_do() {
        assert!(error(&OpError::NeedsAuthentication("x".into())).contains("агент паролей"));
        assert!(error(&OpError::Busy("/srv is in use".into())).starts_with("Том занят"));
    }
}
