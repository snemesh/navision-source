// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Поблизости»: what the search found — devices with a name and, as the
//! user chose («Дополнительно» → «Устройства без имени»), those without one
//! that look like headphones, speakers, keyboards or mice — each pairs from
//! its row. The rest without a name wait under one row «Ещё N устройств без
//! имени», shown on a press. The list filters by kind, puts the nearest
//! first (or keeps the order found) and searches over again on a press. The
//! notes under it say what to do when an Apple keyboard does not show.

use super::*;
use nova_system::{Distance, DeviceKind, KindGroup};

/// The filter's segments, in [`KindGroup::ALL`]'s order.
const FILTERS: [&str; 4] = ["Все", "Звук", "Ввод", "Прочее"];

/// The group at `y` under its head; returns where its notes end.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame, what it shows, where and the measure; each is used once
pub(super) fn group(c: &mut Ctx, model: &BluetoothModel, b: &Bluetooth, mx: f32, y: f32, mw: f32, bottom: f32, m: &mut dyn Measure) -> f32 {
    let y = head(c, model, b, mx, y + row::GROUP_GAP, mw, m);
    let (rows, kept) = rows(model, b);
    let mut g = Group::new(c, "set-bt-near", mx, y, mw);
    if rows.is_empty() && kept.is_empty() && b.nameless.is_empty() {
        let (title, sub) = if model.filter == KindGroup::All {
            ("Ищем устройства…", "Включите устройство и переведите его в режим сопряжения")
        } else {
            ("Устройств этого типа рядом нет", "Включите устройство и переведите его в режим сопряжения — или выберите «Все»")
        };
        g.row(c, Row::new("set-bt-near-none", title, sub, Trail::None).icon(Icon::Search, c.input.theme.accent.sky), m);
    }
    let pairing = b.pairing.as_ref().map(|p| p.address.as_str());
    for (i, d) in rows.iter().enumerate() {
        let about = if d.unnamed { words::about_unnamed(d) } else { words::about(d, "") };
        let (sub, buttons): (String, Buttons) = match pairing {
            Some(a) if a == d.address => ("Подключение…".into(), Vec::new()),
            Some(_) => (about, Vec::new()),
            None => (about, vec![(Tint::Clear, "Подключить", Action::System(SystemChange::Pair { address: d.address.clone() }))]),
        };
        device_row(c, &mut g, &format!("set-bt-near-{i}"), d, &sub, buttons, None, m);
    }
    if let Some((title, sub)) = kept_row(&kept, b) {
        let size = Size::S;
        let (label, action) = if model.more { ("Скрыть", BluetoothAction::More(false)) } else { ("Показать", BluetoothAction::More(true)) };
        let can = !kept.is_empty();
        let trail = if can { Trail::Space(c.button_width(size, label, m), size.height()) } else { Trail::None };
        let placed = g.row(c, Row::new("set-bt-near-nameless", &title, &sub, trail).icon(Icon::Bluetooth, c.input.theme.accent.sky), m);
        if can {
            let right = placed.control.x + placed.control.w;
            c.row_buttons("set-bt-near-nameless-btn", &title, right, placed.control.y, size, &[(Tint::Clear, label, action.into())], m);
        }
    }
    let y = g.end(c);
    let own = b.nearby.iter().any(|d| d.unnamed && d.maker == "Apple" && d.kind == DeviceKind::Phone)
        || b.nameless.iter().any(|n| n.maker == "Apple" && n.kind == DeviceKind::Phone);
    let own = if own { "Свой iPhone или Mac появится здесь по имени, пока на нём открыты настройки Bluetooth" } else { "" };
    let apple = apple_hint(b);
    c.footnotes(mx, y, mw, bottom, &[own, apple[0].as_str(), apple[1].as_str()], m)
}

/// The head: «Поблизости», whether it searches, the filter by kind and
/// «Искать заново». Returns where the group starts.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame, what it shows, where and the measure; each is used once
fn head(c: &mut Ctx, model: &BluetoothModel, b: &Bluetooth, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let h = Size::M.height();
    let title = c.ts(13.0, 600, c.text_color());
    let ty = y + (h - 13.0 * 1.3) / 2.0;
    c.text((x + 2.0, ty), "Поблизости", title);
    let tw = m.text_width("Поблизости", &title);
    // At the right: the filter, then «Искать заново».
    let again = Action::System(SystemChange::BluetoothSet(nova_system::BluetoothSet::Rescan));
    let label = "Искать заново";
    let size = Size::S;
    let bw = c.button_width(size, label, m);
    c.row_buttons("set-bt-near-again", "Поблизости", x + w, y + (h - size.height()) / 2.0, size, &[(Tint::Clear, label, again)], m);
    let chosen = KindGroup::ALL.iter().position(|g| *g == model.filter).unwrap_or(0);
    let items = one_of(&FILTERS, chosen);
    let sw = c.segments_width(&items, m);
    let sx = x + w - bw - button::ROW_GAP * 2.0 - sw;
    let pick = |k: usize| Action::from(BluetoothAction::Filter(KindGroup::ALL[k]));
    c.segmented("set-bt-filter", RectF::new(sx, y, sw, h), &FILTERS, chosen, Tint::Clear, pick, m);
    // «Идёт поиск…» where it fits before the filter; a narrow window keeps the filter.
    let searching = "Идёт поиск…";
    let st = c.ts(12.0, 400, c.text2());
    let at = x + 2.0 + tw + 8.0;
    if b.discovering && at + m.text_width(searching, &st) + 8.0 <= sx {
        c.text((at, ty + 1.0), searching, st);
    }
    y + h + row::HEAD.1
}

/// The rows to show, in their order, and the devices without a name the
/// user's choice keeps under the last row (shown among the rows too while
/// «Показать» is on): filtered by kind, the nearest first when chosen.
fn rows<'b>(model: &BluetoothModel, b: &'b Bluetooth) -> (Vec<&'b Device>, Vec<&'b Device>) {
    let fits: Vec<&Device> = b.nearby.iter().filter(|d| model.filter.holds(d.kind)).collect();
    let unnamed = model.prefs.unnamed;
    let kept: Vec<&Device> = fits.iter().copied().filter(|d| d.unnamed && !unnamed.shows(d.kind)).collect();
    let mut rows: Vec<&Device> = fits.into_iter().filter(|d| !d.unnamed || model.more || unnamed.shows(d.kind)).collect();
    if model.prefs.near_first {
        // By how far, not by the signal itself: rows do not jump at every
        // breath of it, and keep the order found within a distance.
        let rank = |d: &&Device| match d.distance() {
            Some(Distance::Near) => 0,
            Some(Distance::Room) => 1,
            Some(Distance::Far) => 2,
            None => 3,
        };
        rows.sort_by_key(rank);
    }
    (rows, kept)
}

/// The row of devices without a name kept out of the list (and the
/// service's count of the farthest of a crowd): how many, and of whom;
/// `None` for none.
fn kept_row(kept: &[&Device], b: &Bluetooth) -> Option<(String, String)> {
    let far: usize = b.nameless.iter().map(|n| usize::from(n.count)).sum();
    let n = kept.len() + far;
    if n == 0 {
        return None;
    }
    let mut makers: Vec<(&str, usize)> = Vec::new();
    for d in kept {
        let maker = if d.maker.is_empty() { "другие" } else { d.maker.as_str() };
        match makers.iter_mut().find(|(m, _)| *m == maker) {
            Some((_, k)) => *k += 1,
            None => makers.push((maker, 1)),
        }
    }
    makers.sort_by(|a, b| (a.0 == "другие").cmp(&(b.0 == "другие")).then(b.1.cmp(&a.1)));
    let who: Vec<String> = makers.iter().map(|(m, k)| format!("{m} × {k}")).collect();
    let what = if kept.iter().all(|d| matches!(d.kind, DeviceKind::Phone | DeviceKind::Computer | DeviceKind::Watch | DeviceKind::Other)) {
        "Телефоны и часы"
    } else {
        "Рядом"
    };
    let mut sub = if who.is_empty() { String::new() } else { format!("{what}: {}", who.join(", ")) };
    if far > 0 {
        if !sub.is_empty() {
            sub.push_str(" · ");
        }
        sub.push_str(&format!("ещё {far} далеко"));
    }
    Some((format!("Ещё {n} {} без имени", nova_words::plural(n, ["устройство", "устройства", "устройств"])), sub))
}

/// What to do about an Apple keyboard or mouse: pair it when it is found,
/// unplug it when it is on a cable, else how to make it show.
pub(super) fn apple_hint(b: &Bluetooth) -> [String; 2] {
    let apple = |d: &&Device| matches!(d.kind, DeviceKind::Keyboard | DeviceKind::Mouse) && !d.unnamed && (d.maker == "Apple" || d.name.starts_with("Magic "));
    match (b.nearby.iter().find(apple), b.cabled.first()) {
        (Some(d), _) if b.pairing.is_none() => [format!("Нашли «{}»: нажмите «Подключить» рядом с названием", d.name), String::new()],
        (Some(_), _) => [String::new(), String::new()],
        (None, Some(name)) => {
            // A trackpad is «он», a keyboard and a mouse «она».
            let (her, she, tied) = if name.contains("Trackpad") { ("его", "он", "связан") } else { ("её", "она", "связана") };
            [
                format!("«{name}» на кабеле — отсоедините его, чтобы найти {her}"),
                format!("Если {she} {tied} с Mac, выключите там Bluetooth, затем выключите и включите {her}"),
            ]
        }
        (None, None) => [
            "Не видно устройства Apple? Забудьте его на Mac или выключите там Bluetooth".into(),
            "Затем отсоедините кабель, выключите и включите его — оно появится здесь".into(),
        ],
    }
}
