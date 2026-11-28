// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Bluetooth's list: the radio and the computer's name, a pairing under
//! way, «Мои устройства» — each connects from its row and opens its page by
//! «›» — headphones that cannot play (PipeWire has no Bluetooth plugin), the
//! devices nearby ([`super::nearby`]) and the way to «Дополнительно».

use super::*;
use nova_system::bluetooth::SOUND_PACKAGE;

pub(super) fn page(c: &mut Ctx, model: &BluetoothModel, b: &Bluetooth, area: RectF, m: &mut dyn Measure) {
    // The page runs on below the window and scrolls: notes are not cut.
    let (mx, mw, bottom) = (area.x, area.w, f32::INFINITY);
    let sky = c.input.theme.accent.sky;
    let sub = if b.blocked {
        "Выключен переключателем на компьютере".to_owned()
    } else if b.on {
        format!("Этот компьютер виден как «{}»", b.name)
    } else {
        "Выключен".to_owned()
    };
    let mut g = Group::new(c, "set-bt-group", mx, area.y, mw);
    g.row(c, Row::new("set-bt", "Bluetooth", &sub, Trail::Switch(b.on, Action::System(SystemChange::Bluetooth(!b.on)))).icon(Icon::Bluetooth, sky), m);
    let mut y = g.end(c);
    if let Some(p) = &b.pairing {
        y = pairing::card(c, mx, y + row::GROUP_GAP, mw, p, m);
    }
    if !b.devices.is_empty() {
        y = mine(c, b, mx, y, mw, m);
    }
    // Above the list, not under it: the list grows while it searches, and
    // a row under it would move away between press and release (stand, 15.11).
    let mut g = Group::new(c, "set-bt-more", mx, y + row::GROUP_GAP, mw);
    let more = Action::from(BluetoothAction::Open(BluetoothPage::More));
    g.row(c, Row::new("set-bt-more", "Дополнительно", "Имя и видимость компьютера, поиск, сброс адаптера", Trail::Link(more)), m);
    let y = g.end(c);
    if b.on {
        nearby::group(c, model, b, mx, y, mw, bottom, m);
    } else {
        c.footnotes(mx, y, mw, bottom, &["Включите Bluetooth, чтобы найти устройства рядом"], m);
    }
}

/// «Мои устройства»: each paired device with its state; one not connected
/// connects from its row, every one opens its page. Returns the bottom.
fn mine(c: &mut Ctx, b: &Bluetooth, mx: f32, y: f32, mw: f32, m: &mut dyn Measure) -> f32 {
    let y = c.group_title(mx, y + row::GROUP_GAP, "Мои устройства");
    let mut g = Group::new(c, "set-bt-mine", mx, y, mw);
    for (i, d) in b.devices.iter().enumerate() {
        let sub = words::about(d, &status(b, d));
        let open = Action::from(BluetoothAction::Open(BluetoothPage::Device(d.address.clone())));
        let buttons: Buttons = if b.on && !d.connected {
            vec![(Tint::Clear, "Подключить", Action::System(SystemChange::Device { address: d.address.clone(), connect: true }))]
        } else {
            Vec::new()
        };
        device_row(c, &mut g, &format!("set-bt-mine-{i}"), d, &sub, buttons, Some(open), m);
    }
    if let Some([title, sub]) = no_sound(b) {
        g.row(c, Row::new("set-bt-no-sound", &title, &sub, Trail::None).icon(Icon::VolumeOff, c.input.theme.accent.rose), m);
    }
    g.end(c)
}

/// A paired device's state in words: connected (with its charge), and
/// silent when it should play but cannot.
pub(super) fn status(b: &Bluetooth, d: &Device) -> String {
    let mut status = match (d.connected, d.battery) {
        (true, Some(pct)) => format!("подключено · {pct}%"),
        (true, None) => "подключено".to_owned(),
        (false, _) => "не подключено".to_owned(),
    };
    if d.connected && b.silent(d) {
        status.push_str(" · без звука");
    }
    status
}

/// Why the headphones and speakers stay silent and what brings their sound,
/// while PipeWire cannot reach Bluetooth; `None` when nothing is lost.
pub(super) fn no_sound(b: &Bluetooth) -> Option<[String; 2]> {
    b.devices.iter().any(|d| b.silent(d)).then(|| {
        [
            "Звук в Bluetooth не идёт: нет модуля PipeWire".to_owned(),
            format!("Поставьте пакет {SOUND_PACKAGE} и перезапустите WirePlumber — или попросите Помощника"),
        ]
    })
}
