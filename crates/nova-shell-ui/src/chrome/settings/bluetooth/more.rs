// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Bluetooth → «Дополнительно»: the computer — its name as others see it
//! and being visible to them; the search — how devices without a name show,
//! the nearest first, pairing by an address; when nothing connects — forget
//! and pair again, the adapter switched off and on, whether sound reaches
//! Bluetooth at all.

use super::*;
use nova_settings::Unnamed;
use nova_system::{bluetooth::SOUND_PACKAGE, BluetoothSet};

/// The choices of «Устройства без имени», in [`Unnamed::ALL`]'s order.
const UNNAMED: [&str; 3] = ["Звук и ввод", "Все", "Скрыть"];

pub(super) fn page(c: &mut Ctx, model: &BluetoothModel, b: &Bluetooth, area: RectF, m: &mut dyn Measure) {
    // The page runs on below the window and scrolls: notes are not cut.
    let (mx, mw, bottom) = (area.x, area.w, f32::INFINITY);

    let y = c.group_title(mx, area.y, "Этот компьютер");
    let mut g = Group::new(c, "set-bt-pc", mx, y, mw);
    let save = Action::from(BluetoothAction::SaveName);
    field_row(c, &mut g, "set-bt-name", ("Имя", "Так его видят другие устройства"), (&model.name, FieldId::BtName), ("Сохранить", save), m);
    let visible = Action::System(SystemChange::BluetoothSet(BluetoothSet::Visible(!b.discoverable)));
    let sub = visible_sub(b);
    g.row(c, Row::new("set-bt-visible", "Виден другим устройствам", &sub, Trail::Switch(b.discoverable, visible)), m);
    let y = g.end(c);

    let y = c.group_title(mx, y + row::GROUP_GAP, "Поиск устройств");
    let mut g = Group::new(c, "set-bt-search", mx, y, mw);
    let chosen = Unnamed::ALL.iter().position(|u| *u == model.prefs.unnamed).unwrap_or(0);
    let pick = |k: usize| Action::from(BluetoothAction::Unnamed(Unnamed::ALL[k]));
    let trail = Trail::Segments { items: one_of(&UNNAMED, chosen), tint: Tint::Clear, checks: false, action: &pick };
    let sub = "Показывать строками — с производителем, типом, расстоянием и адресом";
    g.row(c, Row::new("set-bt-unnamed", "Устройства без имени", sub, trail), m);
    let near = model.prefs.near_first;
    let sw = Trail::Switch(near, BluetoothAction::NearFirst(!near).into());
    g.row(c, Row::new("set-bt-near-first", "Сначала ближние", "Иначе — в порядке, в котором нашлись", sw), m);
    let pair = Action::from(BluetoothAction::PairAddress);
    let words = ("Подключить по адресу", "Если устройства нет в списке");
    field_row(c, &mut g, "set-bt-address", words, (&model.address, FieldId::BtAddress), ("Подключить", pair), m);
    let y = g.end(c);

    let y = c.group_title(mx, y + row::GROUP_GAP, "Если не подключается");
    let mut g = Group::new(c, "set-bt-help", mx, y, mw);
    let list = Action::from(BluetoothAction::Open(BluetoothPage::List));
    let sub = "Откройте устройство в «Мои устройства» и нажмите «Забыть»; на устройстве зажмите кнопку сопряжения";
    g.row(c, Row::new("set-bt-again", "Забыть и подключить заново", sub, Trail::Link(list)), m);
    let reset = Action::System(SystemChange::BluetoothSet(BluetoothSet::Reset));
    let sub = "Выключает и включает адаптер; устройства вернутся сами";
    let size = Size::S;
    let placed = g.row(c, Row::new("set-bt-reset", "Сбросить адаптер Bluetooth", sub, Trail::Space(c.button_width(size, "Сбросить", m), size.height())), m);
    let right = placed.control.x + placed.control.w;
    c.row_buttons("set-bt-reset-btn", "Сбросить адаптер Bluetooth", right, placed.control.y, size, &[(Tint::Clear, "Сбросить", reset)], m);
    let (sub, value) = if b.plugin_missing {
        (format!("Нет модуля PipeWire: поставьте пакет {SOUND_PACKAGE} и перезапустите WirePlumber — или попросите Помощника"), "Не работает")
    } else {
        (format!("Пакет {SOUND_PACKAGE} установлен: звук до наушников доходит"), "Работает")
    };
    let st = c.ts(row::TITLE.0, 400, if b.plugin_missing { c.input.theme.accent.rose[1] } else { c.text2() });
    let w = m.text_width(value, &st);
    let placed = g.row(c, Row::new("set-bt-sound", "Звук по Bluetooth", &sub, Trail::Space(w, row::TITLE.1)), m);
    c.text((placed.control.x, placed.control.y + (row::TITLE.1 - row::TITLE.0 * 1.3) / 2.0), value.to_owned(), st);
    let y = g.end(c);
    let off = if b.on { "" } else { "Bluetooth выключен: имя сохранится, а видимость и подключение заработают, когда он включится" };
    c.footnotes(mx, y, mw, bottom, &[model.note.as_str(), off], m);
}

/// How long the computer stays visible, in words.
fn visible_sub(b: &Bluetooth) -> String {
    // The time first: a long line is cut at its end.
    let what = "чтобы подключиться с телефона или другого компьютера";
    match b.visible_for {
        0 => format!("Пока не выключите: {what}"),
        s if s % 60 == 0 => {
            let n = (s / 60) as usize;
            format!("Выключится сам через {n} {}: {what}", nova_words::plural(n, ["минуту", "минуты", "минут"]))
        }
        s => format!("Выключится сам через {s} с: {what}"),
    }
}

/// A row with a field and a button at its right: the name typed for the
/// computer, an address to pair with.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame, the group, which row, its words, field, button and the measure
type FieldOf<'x> = (&'x nova_settings::Field, FieldId);

fn field_row(c: &mut Ctx, g: &mut Group, id: &str, (title, sub): (&str, &str), (field, fid): FieldOf, (label, action): (&str, Action), m: &mut dyn Measure) {
    const FIELD_W: f32 = 170.0;
    let size = Size::M;
    let bw = c.button_width(size, label, m);
    let h = field::geo::H;
    let placed = g.row(c, Row::new(id, title, sub, Trail::Space(FIELD_W + button::ROW_GAP + bw, h.max(size.height()))), m);
    let r = placed.control;
    let fx = r.x + r.w - bw - button::ROW_GAP - FIELD_W;
    let rect = RectF::new(fx, r.y + (r.h - h) / 2.0, FIELD_W, h);
    c.field(&format!("{id}-field"), rect, &FieldView::of(field), 1, &|at| Action::from(SpeechAction::Caret(fid, at)), m);
    c.row_buttons(&format!("{id}-btn"), title, r.x + r.w, r.y + (r.h - size.height()) / 2.0, size, &[(Tint::Clear, label, action)], m);
}
