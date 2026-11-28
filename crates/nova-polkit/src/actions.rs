// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the dialog says is being asked, in Russian: «Диски» хотят
//! отформатировать /dev/nvme1n1. udisks2 shares one action among many
//! operations (`modify-device` formats, partitions and renames), but tells
//! which one in the untranslated message template it hands polkit
//! (`polkit.message`, "Authentication is required to format $(drive)"), so
//! the template is matched first, then the action id; the device comes
//! from the details. An action this table does not know shows polkit's own
//! message. A command an agent wants to run as root has words of its
//! own ([`crate::root`]).

use crate::{asker::Asker, phone, root, Request};

/// The dialog's words for a request.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Text {
    /// «Диски» хотят отформатировать /dev/nvme1n1.
    pub subtitle: String,
    /// The drive the device belongs to, when the details name it apart
    /// from the device.
    pub detail: Option<String>,
    /// The command of a root request (`org.novaos.root.run`), shown whole.
    pub command: Option<root::Command>,
}

/// udisks2's message templates (after "Authentication is required to "),
/// as udisksd 2.10 has them; `{}` stands for the device.
const TEMPLATES: &[(&str, &str)] = &[
    ("format $(drive)", "отформатировать {}"),
    ("format a namespace on $(drive)", "отформатировать пространство имён NVMe на {}"),
    ("create a partition on $(drive)", "создать раздел на {}"),
    ("modify the partition on device $(drive)", "изменить раздел {}"),
    ("change the filesystem label on $(drive)", "переименовать том {}"),
    ("change the filesystem UUID on $(drive)", "сменить UUID файловой системы на {}"),
    ("change ownership of the filesystem on $(drive)", "сменить владельца файловой системы на {}"),
    ("check the filesystem on $(drive)", "проверить файловую систему на {}"),
    ("repair the filesystem on $(drive)", "исправить файловую систему на {}"),
    ("resize the filesystem on $(drive)", "изменить размер файловой системы на {}"),
    ("mount $(drive)", "подключить {}"),
    ("mount $(drive) referenced in the /etc/fstab file", "подключить {} из /etc/fstab"),
    ("unmount $(drive) mounted by another user", "отключить {}, подключённый другим пользователем"),
    ("unmount $(drive) referenced in the /etc/fstab file", "отключить {} из /etc/fstab"),
    ("unlock the encrypted device $(drive)", "разблокировать зашифрованный {}"),
    ("lock the encrypted device $(drive) unlocked by another user", "заблокировать {}, разблокированный другим пользователем"),
    ("resize the encrypted device $(drive)", "изменить размер зашифрованного {}"),
    ("convert device $(drive) to a different LUKS version.", "перевести {} на другую версию LUKS"),
    ("back up the encrypted header of $(device.name)", "сохранить заголовок шифрования {}"),
    ("restore the encrypted header on $(device.name)", "восстановить заголовок шифрования {}"),
    ("open $(drive).", "открыть {} напрямую"),
    ("open $(drive) for benchmarking", "открыть {} для теста скорости"),
    ("open $(drive) for reading", "прочитать {} целиком"),
    ("open $(drive) for writing", "записать на {} напрямую"),
    ("perform a secure erase of $(drive)", "безвозвратно стереть {}"),
    ("perform a sanitize operation of $(drive)", "безвозвратно стереть {}"),
    ("power off $(drive)", "выключить питание {}"),
    ("eject $(drive)", "извлечь {}"),
    ("put $(drive) in standby mode", "усыпить {}"),
    ("wake up $(drive) from standby mode", "разбудить {}"),
    ("check power state for $(drive)", "узнать состояние питания {}"),
    ("configure settings for $(drive)", "изменить настройки {}"),
    ("rescan $(drive)", "пересканировать {}"),
    ("update SMART data from $(drive)", "обновить данные SMART {}"),
    ("set SMART data from a blob on $(drive)", "загрузить данные SMART для {}"),
    ("enable SMART on $(drive)", "включить SMART на {}"),
    ("disable SMART on $(drive)", "выключить SMART на {}"),
    ("start a SMART self-test on $(drive)", "запустить самопроверку {}"),
    ("abort a SMART self-test on $(drive)", "прервать самопроверку {}"),
    ("start a device self-test on $(drive)", "запустить самопроверку {}"),
    ("abort a device self-test on $(drive)", "прервать самопроверку {}"),
    ("activate swapspace on $(drive)", "включить подкачку на {}"),
    ("deactivate swapspace on $(drive)", "выключить подкачку на {}"),
    ("set swapspace label on $(drive)", "переименовать подкачку на {}"),
    ("set swapspace UUID on $(drive)", "сменить UUID подкачки на {}"),
    ("set up a loop device", "подключить образ диска"),
    ("modify the loop device $(drive)", "изменить образ {}"),
    ("delete the loop device $(drive)", "отключить образ {}"),
    ("add an entry to the /etc/fstab file", "добавить запись в /etc/fstab"),
    ("remove an entry from /etc/fstab file", "убрать запись из /etc/fstab"),
    ("modify the /etc/fstab file", "изменить /etc/fstab"),
    ("add an entry to the /etc/crypttab file", "добавить запись в /etc/crypttab"),
    ("remove an entry from the /etc/crypttab file", "убрать запись из /etc/crypttab"),
    ("modify the /etc/crypttab file", "изменить /etc/crypttab"),
    ("modify the system configuration", "изменить настройки дисков в системе"),
    ("read system-level secrets", "прочитать пароли дисков из настроек системы"),
    ("cancel a job", "отменить задачу с диском"),
    ("create a RAID array", "создать RAID-массив"),
    ("delete a RAID array", "удалить RAID-массив"),
    ("start a RAID array", "запустить RAID-массив"),
    ("stop a RAID array", "остановить RAID-массив"),
    ("add a device to a RAID array", "добавить устройство в RAID-массив"),
    ("remove a device from a RAID array", "убрать устройство из RAID-массива"),
];

/// Action ids (variants such as `-system` and `-other-seat` stripped).
const ACTIONS: &[(&str, &str)] = &[
    ("org.freedesktop.udisks2.modify-device", "изменить {}"),
    ("org.freedesktop.udisks2.modify-drive-settings", "изменить настройки {}"),
    ("org.freedesktop.udisks2.filesystem-mount", "подключить {}"),
    ("org.freedesktop.udisks2.filesystem-fstab", "подключить {} из /etc/fstab"),
    ("org.freedesktop.udisks2.filesystem-mount-other-user", "подключить {} другого пользователя"),
    ("org.freedesktop.udisks2.filesystem-unmount-others", "отключить {}, подключённый другим пользователем"),
    ("org.freedesktop.udisks2.filesystem-take-ownership", "сменить владельца файловой системы на {}"),
    ("org.freedesktop.udisks2.encrypted-unlock", "разблокировать зашифрованный {}"),
    ("org.freedesktop.udisks2.encrypted-unlock-crypttab", "разблокировать {} из /etc/crypttab"),
    ("org.freedesktop.udisks2.encrypted-lock-others", "заблокировать {}, разблокированный другим пользователем"),
    ("org.freedesktop.udisks2.encrypted-change-passphrase", "сменить пароль шифрования {}"),
    ("org.freedesktop.udisks2.ata-smart-update", "обновить данные SMART {}"),
    ("org.freedesktop.udisks2.ata-smart-simulate", "загрузить данные SMART для {}"),
    ("org.freedesktop.udisks2.ata-smart-selftest", "запустить самопроверку {}"),
    ("org.freedesktop.udisks2.ata-smart-enable-disable", "включить или выключить SMART на {}"),
    ("org.freedesktop.udisks2.ata-check-power", "узнать состояние питания {}"),
    ("org.freedesktop.udisks2.ata-standby", "усыпить {}"),
    ("org.freedesktop.udisks2.ata-secure-erase", "безвозвратно стереть {}"),
    ("org.freedesktop.udisks2.nvme-smart-update", "обновить данные о здоровье {}"),
    ("org.freedesktop.udisks2.nvme-smart-selftest", "запустить самопроверку {}"),
    ("org.freedesktop.udisks2.nvme-sanitize", "безвозвратно стереть {}"),
    ("org.freedesktop.udisks2.nvme-format-namespace", "отформатировать {}"),
    ("org.freedesktop.udisks2.open-device", "открыть {} напрямую"),
    ("org.freedesktop.udisks2.power-off-drive", "выключить питание {}"),
    ("org.freedesktop.udisks2.eject-media", "извлечь {}"),
    ("org.freedesktop.udisks2.rescan", "пересканировать {}"),
    ("org.freedesktop.udisks2.manage-swapspace", "включить или выключить подкачку на {}"),
    ("org.freedesktop.udisks2.manage-md-raid", "изменить RAID-массив"),
    ("org.freedesktop.udisks2.loop-setup", "подключить образ диска"),
    ("org.freedesktop.udisks2.loop-modify-others", "изменить образ {} другого пользователя"),
    ("org.freedesktop.udisks2.loop-delete-others", "отключить образ {} другого пользователя"),
    ("org.freedesktop.udisks2.modify-system-configuration", "изменить настройки дисков в системе"),
    ("org.freedesktop.udisks2.read-system-configuration-secrets", "прочитать пароли дисков из настроек системы"),
    ("org.freedesktop.udisks2.cancel-job", "отменить задачу с диском"),
    ("org.freedesktop.udisks2.cancel-job-other-user", "отменить задачу с диском другого пользователя"),
    ("org.freedesktop.login1.reboot", "перезагрузить компьютер"),
    ("org.freedesktop.login1.power-off", "выключить компьютер"),
    ("org.freedesktop.login1.suspend", "усыпить компьютер"),
    ("org.freedesktop.login1.hibernate", "перевести компьютер в гибернацию"),
    ("org.freedesktop.timedate1.set-time", "изменить время"),
    ("org.freedesktop.timedate1.set-timezone", "сменить часовой пояс"),
    ("org.freedesktop.hostname1.set-hostname", "сменить имя компьютера"),
    ("org.freedesktop.hostname1.set-static-hostname", "сменить имя компьютера"),
    ("org.freedesktop.systemd1.manage-units", "управлять службой {unit}"),
    ("org.freedesktop.packagekit.package-install", "установить программы"),
    ("org.freedesktop.packagekit.package-remove", "удалить программы"),
    ("org.freedesktop.packagekit.system-update", "обновить систему"),
];

/// Endings that name a variant of an action rather than another action.
const VARIANTS: [&str; 5] = ["-system", "-other-seat", "-multiple-sessions", "-ignore-inhibit", "-trusted"];

const PREFIX: &str = "Authentication is required to ";

/// The dialog's words for `req`, asked by `asker` when it is known.
pub fn describe(req: &Request, asker: Option<&Asker>) -> Text {
    if req.action_id == root::ACTION {
        return root::describe(req);
    }
    if req.action_id == phone::ACTION {
        return phone::describe(req);
    }
    // polkitd hands an agent none of udisks's details, only its message
    // with them filled in: the operation and the drive are read back from
    // it by the template it was made from.
    let read = from_message(req);
    let named = read.as_ref().and_then(|r| r.value.as_deref());
    let device = req.detail("device").or_else(|| req.detail("device.name")).or(named.filter(|_| read.as_ref().is_some_and(|r| r.key == "device.name")));
    let drive = req.detail("drive").or(named.filter(|_| read.as_ref().is_some_and(|r| r.key == "drive")));
    let target = device.or(drive).unwrap_or("диск");
    let detail = drive.filter(|d| device.is_some_and(|dev| dev != *d && !d.ends_with(&format!("({dev})")))).map(str::to_owned);
    let phrase = by_template(req).or(read.as_ref().map(|r| r.phrase)).or_else(|| by_action(req)).map(|p| fill(p, target, req));
    let subtitle = match (phrase, asker) {
        (Some(p), Some(a)) => format!("«{}» {} {p}", a.name, a.wants()),
        (Some(p), None) => capitalize(&p),
        (None, _) if !req.message.trim().is_empty() => req.message.trim().to_owned(),
        (None, _) => format!("Нужно разрешение на {}", req.action_id),
    };
    Text { subtitle, detail, command: None }
}

/// The Russian phrase by udisks's template, when polkit hands it over.
fn by_template(req: &Request) -> Option<&'static str> {
    req.detail("polkit.message").and_then(|m| m.strip_prefix(PREFIX)).and_then(|t| TEMPLATES.iter().find(|(en, _)| *en == t).map(|(_, ru)| *ru))
}

/// The Russian phrase by the action.
fn by_action(req: &Request) -> Option<&'static str> {
    let id = base(&req.action_id);
    ACTIONS.iter().find(|(a, _)| *a == id).map(|(_, ru)| *ru)
}

/// A message read back by its template: the phrase, and the value polkitd
/// put in the template's slot (`$(drive)`), with the slot's name.
struct Read {
    phrase: &'static str,
    key: &'static str,
    value: Option<String>,
}

/// The template `req`'s message was filled in from, when polkit's own
/// English one: the longest that fits, so «mount $(drive) referenced in
/// the /etc/fstab file» wins over «mount $(drive)».
fn from_message(req: &Request) -> Option<Read> {
    let text = req.message.trim().strip_prefix(PREFIX)?;
    let mut best: Option<(usize, Read)> = None;
    for (en, ru) in TEMPLATES {
        let fits = match en.split_once("$(").and_then(|(before, rest)| rest.split_once(')').map(|(key, after)| (before, key, after))) {
            Some((before, key, after)) => text
                .strip_prefix(before)
                .and_then(|t| t.strip_suffix(after))
                .filter(|v| !v.is_empty())
                .map(|v| (before.len() + after.len(), Read { phrase: ru, key, value: Some(v.to_owned()) })),
            None => (text == *en).then_some((en.len(), Read { phrase: ru, key: "", value: None })),
        };
        if let Some((len, read)) = fits {
            if best.as_ref().is_none_or(|(l, _)| len > *l) {
                best = Some((len, read));
            }
        }
    }
    best.map(|(_, read)| read)
}

/// The action id without its variant endings.
fn base(action: &str) -> &str {
    let mut id = action;
    while let Some(stripped) = VARIANTS.iter().find_map(|v| id.strip_suffix(v)) {
        id = stripped;
    }
    id
}

/// `{}` is the device; `{key}` is that detail. The slots are the phrase's:
/// what fills them is put in as it is, braces and all (a drive's name comes
/// from its firmware).
fn fill(phrase: &str, target: &str, req: &Request) -> String {
    let (mut out, mut rest) = (String::new(), phrase);
    while let Some(start) = rest.find('{') {
        let Some(len) = rest[start..].find('}') else { break };
        out.push_str(&rest[..start]);
        match &rest[start + 1..start + len] {
            "" => out.push_str(target),
            key => out.push_str(req.detail(key).unwrap_or("")),
        }
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    out.trim().to_owned()
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(action: &str, details: &[(&str, &str)]) -> Request {
        Request {
            action_id: action.into(),
            message: "Authentication is required to do something".into(),
            details: details.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Request::default()
        }
    }

    fn disks() -> Asker {
        Asker { name: "Диски".into(), plural: true }
    }

    #[test]
    fn udisks_says_which_operation_in_its_template() {
        let r = req("org.freedesktop.udisks2.modify-device", &[("polkit.message", "Authentication is required to format $(drive)"), ("device", "/dev/nvme1n1"), ("drive", "Samsung SSD 990 PRO 2TB (S7KHNJ0X)")]);
        let t = describe(&r, Some(&disks()));
        assert_eq!(t.subtitle, "«Диски» хотят отформатировать /dev/nvme1n1");
        assert_eq!(t.detail.as_deref(), Some("Samsung SSD 990 PRO 2TB (S7KHNJ0X)"));
    }

    #[test]
    fn the_operation_and_drive_come_back_from_polkits_message() {
        let mut r = req("org.freedesktop.udisks2.modify-device", &[("polkit.subject-pid", "1")]);
        r.message = "Authentication is required to format Samsung SSD 990 PRO 2TB (S7KHNJ0X)".into();
        let t = describe(&r, Some(&disks()));
        assert_eq!(t.subtitle, "«Диски» хотят отформатировать Samsung SSD 990 PRO 2TB (S7KHNJ0X)");
        assert_eq!(t.detail, None, "the drive is the target, not a second line");

        r.message = "Authentication is required to format a namespace on WD Elements".into();
        let read = from_message(&r).unwrap();
        assert_eq!(read.value.as_deref(), Some("WD Elements"), "the longest template wins over «format $(drive)»");

        r.message = "Authentication is required to format ".into();
        assert!(from_message(&r).is_none(), "an empty slot is no drive");
    }

    #[test]
    fn without_a_template_the_action_decides() {
        let r = req("org.freedesktop.udisks2.filesystem-mount-system", &[("device", "/dev/sda1")]);
        assert_eq!(describe(&r, Some(&disks())).subtitle, "«Диски» хотят подключить /dev/sda1");
        let r = req("org.freedesktop.udisks2.power-off-drive-other-seat", &[("drive", "WD Elements")]);
        let t = describe(&r, Some(&Asker { name: "udisksctl".into(), plural: false }));
        assert_eq!(t.subtitle, "«udisksctl» хочет выключить питание WD Elements");
        assert_eq!(t.detail, None, "the drive is already the target");
        for a in ["encrypted-unlock-system", "ata-smart-update", "open-device", "filesystem-unmount-others"] {
            let r = req(&format!("org.freedesktop.udisks2.{a}"), &[("device", "/dev/sdb")]);
            assert!(describe(&r, None).subtitle.contains("/dev/sdb"), "{a}");
        }
    }

    #[test]
    fn a_drive_named_after_its_device_is_not_repeated() {
        let r = req("org.freedesktop.udisks2.modify-device", &[("device", "/dev/sda"), ("drive", "Kingston DataTraveler (/dev/sda)")]);
        assert_eq!(describe(&r, None).detail, None);
    }

    #[test]
    fn no_asker_starts_with_the_verb_and_no_device_says_disk() {
        let r = req("org.freedesktop.udisks2.modify-device", &[("polkit.message", "Authentication is required to format $(drive)")]);
        assert_eq!(describe(&r, None).subtitle, "Отформатировать диск");
        let r = req("org.freedesktop.login1.reboot-multiple-sessions", &[]);
        assert_eq!(describe(&r, None).subtitle, "Перезагрузить компьютер");
    }

    #[test]
    fn details_fill_named_slots() {
        let r = req("org.freedesktop.systemd1.manage-units", &[("unit", "ssh.service")]);
        assert_eq!(describe(&r, None).subtitle, "Управлять службой ssh.service");
    }

    #[test]
    fn unknown_actions_show_polkits_own_message() {
        let r = req("com.example.frobnicate", &[("device", "/dev/sda")]);
        assert_eq!(describe(&r, Some(&disks())).subtitle, "Authentication is required to do something");
        let mut r = req("com.example.frobnicate", &[]);
        r.message.clear();
        assert_eq!(describe(&r, None).subtitle, "Нужно разрешение на com.example.frobnicate");
    }

    #[test]
    fn variant_endings_are_stripped_in_any_order() {
        assert_eq!(base("org.freedesktop.login1.power-off-multiple-sessions-ignore-inhibit"), "org.freedesktop.login1.power-off");
        assert_eq!(base("org.freedesktop.udisks2.encrypted-unlock-system"), "org.freedesktop.udisks2.encrypted-unlock");
    }

    /// Lines of a fixture, comments left out.
    fn fixture(text: &str) -> Vec<&str> {
        text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).collect()
    }

    #[test]
    fn udisks_actions_are_the_policys() {
        let policy: Vec<&str> = fixture(include_str!("../fixtures/udisks2-actions.txt")).iter().filter_map(|l| l.split(' ').next()).collect();
        for (id, _) in ACTIONS.iter().filter(|(id, _)| id.starts_with("org.freedesktop.udisks2.")) {
            assert!(policy.contains(id), "{id} is not in udisks2's policy");
        }
        // Every action of udisks2 but RAID and NVMe over Fabrics has words of its own.
        for id in policy.iter().map(|id| base(id)) {
            let elsewhere = ["manage-md-raid", "nvme-connect", "nvme-disconnect", "nvme-set-hostnqn-id"].iter().any(|a| id.ends_with(a));
            assert!(elsewhere || ACTIONS.iter().any(|(a, _)| *a == id), "{id} has no phrase");
        }
    }

    #[test]
    fn udisks_messages_are_the_daemons() {
        let messages = fixture(include_str!("../fixtures/udisksd-messages.txt"));
        for (en, _) in TEMPLATES {
            assert!(messages.contains(en), "udisksd never says «{en}»");
        }
        let elsewhere = ["RAID array", "NVMe over Fabrics", "NVMe Host"];
        for m in messages.iter().filter(|m| !elsewhere.iter().any(|e| m.contains(e))) {
            assert!(TEMPLATES.iter().any(|(en, _)| en == m), "no phrase for udisksd's «{m}»");
        }
    }

    /// #2544: braces in a drive's name were taken for slots of the phrase and
    /// filled from polkit's details («WD {polkit.subject-pid}» showed a pid).
    #[test]
    fn a_drive_named_with_braces_is_shown_as_named() {
        let mut r = req("org.freedesktop.udisks2.modify-device", &[("polkit.subject-pid", "4242")]);
        r.message = "Authentication is required to format WD {polkit.subject-pid} {x} Elements".into();
        assert_eq!(describe(&r, None).subtitle, "Отформатировать WD {polkit.subject-pid} {x} Elements");
        assert_eq!(fill("a {} b {k} c", "{k}", &req("x", &[("k", "{}")])), "a {k} b {} c");
        assert_eq!(fill("no end {", "t", &req("x", &[])), "no end {");
    }

    #[test]
    fn every_template_has_a_phrase_with_at_most_one_device() {
        for (en, ru) in TEMPLATES {
            assert!(!ru.is_empty());
            assert_eq!(en.contains("$("), ru.contains("{}"), "{en}");
        }
    }
}
