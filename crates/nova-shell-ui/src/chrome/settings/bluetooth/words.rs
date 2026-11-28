// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How Settings → Bluetooth speaks of a device: what it is and who made it,
//! how far it seems, its kind's name and colours.

use super::*;
use nova_system::{DeviceKind, Distance};

/// The line under a device: what it is and who made it, how far it seems
/// while searching, then `status` (if any).
pub(super) fn about(d: &Device, status: &str) -> String {
    let what = match (d.kind, d.maker.as_str()) {
        (DeviceKind::Other, "") => "Неизвестное устройство".to_owned(),
        (DeviceKind::Other, maker) => format!("Устройство {maker}"),
        (kind, "") => kind_name(kind).to_owned(),
        (kind, maker) => format!("{} {maker}", kind_name(kind)),
    };
    [Some(what.as_str()), distance(d), Some(status).filter(|s| !s.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The line under a device without a name: how far it seems and its whole
/// address — to tell two apart, to type into «Подключить по адресу». Short
/// enough for «Подключить» to stay beside it.
pub(super) fn about_unnamed(d: &Device) -> String {
    let far = distance(d).map(capital);
    [far.as_deref(), Some(d.address.as_str())].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// How far a device seems, in words; `None` when it was not heard.
pub(super) fn distance(d: &Device) -> Option<&'static str> {
    d.distance().map(|f| match f {
        Distance::Near => "совсем рядом",
        Distance::Room => "в комнате",
        Distance::Far => "далеко",
    })
}

fn capital(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |f| f.to_uppercase().chain(chars).collect())
}

/// What a device is, in words, for its row.
pub(super) fn kind_name(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Headset => "Наушники",
        DeviceKind::Speaker => "Колонка",
        DeviceKind::Keyboard => "Клавиатура",
        DeviceKind::Mouse => "Мышь",
        DeviceKind::Gamepad => "Геймпад",
        DeviceKind::Phone => "Телефон",
        DeviceKind::Computer => "Компьютер",
        DeviceKind::Watch => "Часы",
        DeviceKind::Fitness => "Фитнес-датчик",
        DeviceKind::Display => "Телевизор или экран",
        DeviceKind::Tag => "Метка",
        DeviceKind::Other => "Устройство",
    }
}

pub(super) fn kind_colors(c: &Ctx, kind: DeviceKind) -> [Color; 2] {
    let a = &c.input.theme.accent;
    match kind {
        DeviceKind::Headset | DeviceKind::Speaker => a.rose,
        DeviceKind::Keyboard | DeviceKind::Fitness => a.mint,
        DeviceKind::Mouse | DeviceKind::Gamepad => a.peach,
        DeviceKind::Phone | DeviceKind::Computer | DeviceKind::Watch | DeviceKind::Display | DeviceKind::Tag | DeviceKind::Other => a.sky,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(kind: DeviceKind) -> Device {
        Device { address: "AA".into(), name: "Magic Keyboard".into(), kind, ..Default::default() }
    }

    #[test]
    fn a_device_says_what_it_is_who_made_it_and_how_far() {
        let mut d = dev(DeviceKind::Keyboard);
        assert_eq!(about(&d, "не подключено"), "Клавиатура · не подключено");
        d.maker = "Apple".into();
        d.rssi = Some(-50);
        assert_eq!(about(&d, ""), "Клавиатура Apple · совсем рядом");
        let mut g = dev(DeviceKind::Other);
        g.rssi = Some(-90);
        assert_eq!(about(&g, ""), "Неизвестное устройство · далеко");
        g.maker = "Xiaomi".into();
        g.rssi = Some(-70);
        assert_eq!(about(&g, ""), "Устройство Xiaomi · в комнате");
        assert_eq!(about(&dev(DeviceKind::Fitness), "не подключено"), "Фитнес-датчик · не подключено");
    }

    #[test]
    fn a_nameless_one_says_how_far_and_where_to_find_it() {
        let pods = Device { address: "02:FA:CE:00:00:02".into(), kind: DeviceKind::Headset, rssi: Some(-45), unnamed: true, ..Default::default() };
        assert_eq!(about_unnamed(&pods), "Совсем рядом · 02:FA:CE:00:00:02");
        let far = Device { rssi: Some(-75), kind: DeviceKind::Keyboard, ..pods.clone() };
        assert_eq!(about_unnamed(&far), "В комнате · 02:FA:CE:00:00:02");
        assert_eq!(about_unnamed(&Device { rssi: None, ..far }), "02:FA:CE:00:00:02", "not heard yet: only the address");
    }
}
