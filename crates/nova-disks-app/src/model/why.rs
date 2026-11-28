// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Why a control is dead, in words: what a click on a dead button of the
//! volume card or a dead line of the drive menu says, so no click is ever
//! silent. Pure functions of the snapshot, beside the rules in `actions`
//! that make them dead.

use super::actions::MenuItem;
use super::names;
use nova_disks::{Content, Drive, Snapshot, Volume};

/// The volume card's buttons that can be dead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardButton {
    Mount,
    Unmount,
    Check,
    Format,
    Resize,
    Rename,
}

/// An operation of ours runs on the volume.
pub const BUSY: &str = "С томом идёт операция — дождитесь её конца.";
const SYSTEM: &str = "С этого тома работает Ubuntu";

/// Why `button` of the card of `vol` (in partition `part`) is dead.
pub fn card(snap: &Snapshot, part: &Volume, vol: &Volume, button: CardButton) -> String {
    let kind = names::content_kind(vol);
    let system = vol.system || part.system;
    match button {
        CardButton::Unmount => format!("{SYSTEM}: отмонтировать его нельзя."),
        CardButton::Mount if kind == "apfs" || kind == "refs" => format!("Linux не читает {} без стороннего драйвера.", crate::words::fs_name(&kind)),
        CardButton::Mount | CardButton::Check if !matches!(vol.content, Content::Filesystem { .. }) => "На томе нет файловой системы.".into(),
        CardButton::Mount => "Этот том udisks не монтирует.".into(),
        CardButton::Check => format!("{} не проверяется из «Дисков».", crate::words::fs_name(&kind)),
        CardButton::Format if part.read_only => "Том только для чтения.".into(),
        CardButton::Format => format!("{SYSTEM}: форматировать его нельзя."),
        CardButton::Resize => match nova_disks::resize::limits(snap, &part.id) {
            Err(why) => crate::sheet::resize::refusal(&why),
            Ok(_) if system => format!("{SYSTEM}: его размер не меняют."),
            Ok(_) => "Размер этого тома не меняется.".into(),
        },
        CardButton::Rename => "У этого тома нет ни метки, ни имени раздела, которые можно сменить.".into(),
    }
}

/// Why the menu line `item` of drive `d` is dead (`image`: an attached image).
pub fn menu(item: MenuItem, d: &Drive, image: bool) -> String {
    match item {
        MenuItem::FormatDisk if image => "Подключённый образ не размечают: отключите его и восстановите образ на диск.".into(),
        MenuItem::FormatDisk => "С этого диска работает Ubuntu: разметить его заново нельзя.".into(),
        MenuItem::Restore | MenuItem::PartRestore => "С этого диска работает Ubuntu: восстановить его из образа нельзя.".into(),
        MenuItem::Bench => "Скорость образа — это скорость диска, на котором лежит его файл.".into(),
        MenuItem::Smart | MenuItem::SelfTest => "Диск не отдаёт данные SMART через udisks.".into(),
        MenuItem::Eject => "С этого диска работает Ubuntu: извлечь его нельзя.".into(),
        MenuItem::PowerOff if !d.can_power_off => "Внутренний диск отсюда не выключается.".into(),
        MenuItem::PowerOff => "С этого диска работает Ubuntu: выключить его нельзя.".into(),
        MenuItem::MakeImage | MenuItem::PartImage | MenuItem::Detach | MenuItem::RenameDrive => "Сейчас недоступно.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::actions;
    use nova_disks::fake::server;

    #[test]
    fn every_dead_button_of_the_server_says_why() {
        let s = server();
        for d in &s.drives {
            for part in &d.volumes {
                let vol = names::inner(&s, part);
                let c = actions::card(&s, part, vol);
                let dead = [
                    (CardButton::Check, c.check),
                    (CardButton::Format, c.format),
                    (CardButton::Resize, c.resize),
                    (CardButton::Rename, c.rename),
                    (match c.mount {
                        actions::Mount::Mount(_) => CardButton::Mount,
                        actions::Mount::Unmount(_) => CardButton::Unmount,
                    }, matches!(c.mount, actions::Mount::Mount(true) | actions::Mount::Unmount(true))),
                ];
                for (b, live) in dead {
                    if !live {
                        let why = card(&s, part, vol, b);
                        assert!(why.ends_with('.') && why.len() > 10, "{} {b:?}: {why}", part.device);
                    }
                }
            }
        }
        let pv = &s.drives[0].volumes[2];
        assert!(card(&s, pv, names::inner(&s, pv), CardButton::Unmount).contains("Ubuntu"));
        let apfs = &s.drives[2].volumes[1];
        assert_eq!(card(&s, apfs, apfs, CardButton::Mount), "Linux не читает APFS без стороннего драйвера.");
        assert!(card(&s, apfs, apfs, CardButton::Resize).contains("APFS"));
    }

    #[test]
    fn dead_menu_lines() {
        let s = server();
        for (d, image) in [(&s.drives[0], false), (&s.drives[3], true)] {
            for (item, live, _) in actions::menu(&s, d, image).into_iter().flatten() {
                if !live {
                    assert!(!menu(item, d, image).is_empty());
                }
            }
        }
        assert!(menu(MenuItem::PowerOff, &s.drives[0], false).starts_with("Внутренний"));
    }
}
