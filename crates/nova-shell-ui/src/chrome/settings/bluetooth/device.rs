// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A paired device's page: what it is and its state, connect or disconnect
//! and forget, its address, whether it connects by itself; connected
//! headphones that told their features add their charges, noise control
//! and microphone ([`super::super::headset`]).

use super::*;
use nova_system::BluetoothSet;

pub(super) fn page(c: &mut Ctx, b: &Bluetooth, d: &Device, area: RectF, m: &mut dyn Measure) {
    // The page runs on below the window and scrolls: notes are not cut.
    let (mx, mw, bottom) = (area.x, area.w, f32::INFINITY);
    let mut g = Group::new(c, "set-bt-dev", mx, area.y, mw);
    let connect = if d.connected { "Отключить" } else { "Подключить" };
    let buttons: Buttons = if b.on {
        vec![
            (Tint::Clear, connect, Action::System(SystemChange::Device { address: d.address.clone(), connect: !d.connected })),
            (Tint::Clear, "Забыть", Action::System(SystemChange::Forget { address: d.address.clone() })),
        ]
    } else {
        Vec::new()
    };
    let sub = words::about(d, &list::status(b, d));
    device_row(c, &mut g, "set-bt-dev-head", d, &sub, buttons, None, m);
    if let Some(h) = d.headset.as_ref().filter(|_| d.connected) {
        super::super::headset::cells(c, &mut g, h, m);
    }
    value_row(c, &mut g, "set-bt-dev-address", "Адрес", &d.address, m);
    let auto = Action::System(SystemChange::BluetoothSet(BluetoothSet::AutoConnect { address: d.address.clone(), on: !d.trusted }));
    let sub = if d.trusted { "Когда устройство включено и рядом" } else { "Только когда вы нажмёте «Подключить»" };
    g.row(c, Row::new("set-bt-dev-auto", "Подключаться автоматически", sub, Trail::Switch(d.trusted, auto)), m);
    if let (true, Some([title, sub])) = (b.silent(d), list::no_sound(b)) {
        g.row(c, Row::new("set-bt-no-sound", &title, &sub, Trail::None).icon(Icon::VolumeOff, c.input.theme.accent.rose), m);
    }
    let y = g.end(c);
    let y = super::super::headset::controls(c, d, mx, y, mw, m);
    let off = if b.on { "" } else { "Включите Bluetooth, чтобы подключить или забыть устройство" };
    let forget = "После «Забыть» устройство подключают заново: в режиме сопряжения";
    c.footnotes(mx, y, mw, bottom, &[off, forget], m);
}

/// A row with a value at its right in the secondary colour, as macOS's.
pub(super) fn value_row(c: &mut Ctx, g: &mut Group, id: &str, title: &str, value: &str, m: &mut dyn Measure) {
    let st = c.ts(row::TITLE.0, 400, c.text2());
    let w = m.text_width(value, &st);
    let placed = g.row(c, Row::new(id, title, "", Trail::Space(w, row::TITLE.1)), m);
    c.text((placed.control.x, placed.control.y + (row::TITLE.1 - row::TITLE.0 * 1.3) / 2.0), value.to_owned(), st);
}
