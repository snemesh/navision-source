// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sheets (`.dsheet`): 460 px of dense glass hanging from the title
//! bar over a scrim, sliding down as they open: format a volume, partition
//! a disk, confirm what will be erased, check a volume, SMART data,
//! disk images (`image`), a volume's size.

mod bench;
mod chart;
mod rename;
mod resize;

use super::controls::{field, segments, toggle, FIELD_H, SEG_H, TOGGLE};
use super::{Act, Frame, D};
use nova_paint::wrap;
use crate::sheet::form::{FS, TABLES};
use crate::sheet::{Choice, FieldId, Form, Sheet, Toggle};
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_disks::HealthKind;
use nova_paint::button::{Size, ROW_GAP};
use nova_paint::{Button, Icon, Prim, Tint};
use nova_theme::Color;

pub const WIDTH: f32 = 460.0;
const PAD: (f32, f32) = (18.0, 22.0);
pub(super) const GAP: f32 = 14.0;

/// Laying out a sheet top to bottom.
pub(super) struct Col<'s, 'a> {
    pub d: &'s mut D<'a>,
    pub x: f32,
    pub w: f32,
    pub y: f32,
}

impl Col<'_, '_> {
    pub(super) fn header(&mut self, icon: Icon, fill: [Color; 2], title: &str, about: &str, m: &mut dyn Measure) {
        let (x, y) = (self.x, self.y);
        self.d.ico_on(RectF::new(x, y, 40.0, 40.0), fill, icon, 20.0);
        // A long question takes a second line rather than losing its end.
        let ts = self.d.ts(17.0, 650, self.d.ink());
        let lines = wrap::lines(title, self.w - 52.0, 2, &ts, m).lines;
        let more = (lines.len().max(1) - 1) as f32 * 22.0;
        for (i, l) in lines.into_iter().enumerate() {
            self.d.line(x + 52.0, y + 1.0 + i as f32 * 22.0, 22.0, l, ts);
        }
        let ss = self.d.ts(12.5, 400, self.d.ink2());
        let a = m.ellipsize(about, self.w - 52.0, &ss);
        self.d.line(x + 52.0, y + 23.0 + more, 17.0, a, ss);
        self.y += 40.0 + more + GAP;
    }
    pub(super) fn label(&mut self, text: &str) {
        let st = self.d.ts(12.5, 600, self.d.ink());
        self.d.line(self.x, self.y, 16.0, text, st);
        self.y += 16.0 + 6.0;
    }
    pub(super) fn hint(&mut self, text: &str, color: Color, m: &mut dyn Measure) {
        let st = self.d.ts(12.0, 400, color);
        for l in wrap::lines(text, self.w, usize::MAX, &st, m).lines {
            self.d.line(self.x, self.y, 17.0, l, st);
            self.y += 17.0;
        }
        self.y += GAP;
    }
    pub(super) fn para(&mut self, text: &str, m: &mut dyn Measure) {
        let st = self.d.ts(13.5, 400, self.d.ink());
        for l in wrap::lines(text, self.w, usize::MAX, &st, m).lines {
            self.d.line(self.x, self.y, 20.0, l, st);
            self.y += 20.0;
        }
        self.y += GAP;
    }
    fn segs(&mut self, key: &'static str, labels: &[&str], chosen: usize, act: impl Fn(usize) -> Act, m: &mut dyn Measure) {
        segments(self.d, key, RectF::new(self.x, self.y, self.w, SEG_H), labels, chosen, act, m);
        self.y += SEG_H + 6.0;
    }
    /// A line with a toggle at its right; `dead`: why it does not move
    /// (its title greys, a click on the line or the toggle says why).
    pub(super) fn option(&mut self, title: &str, small: &str, on: bool, t: Toggle, dead: Option<&str>, m: &mut dyn Measure) {
        let (x, y) = (self.x, self.y);
        let bs = self.d.ts(13.0, 600, if dead.is_some() { self.d.ink2() } else { self.d.ink() });
        self.d.line(x, y, 18.0, title, bs);
        let ss = self.d.ts(12.0, 400, self.d.ink2());
        let small = m.ellipsize(small, self.w - TOGGLE.0 - 12.0, &ss);
        self.d.line(x, y + 18.0, 16.0, small, ss);
        if let Some(why) = dead {
            self.d.hit(RectF::new(x, y, self.w, 34.0), Act::Why(why.to_string()));
        }
        toggle(self.d, x + self.w - TOGGLE.0, y + (34.0 - TOGGLE.1) / 2.0, on, Act::Toggle(t), dead);
        self.y += 34.0 + GAP;
    }
    fn field(&mut self, form: &Form, id: FieldId, secret: bool, hint: &str, m: &mut dyn Measure) {
        let r = RectF::new(self.x, self.y, self.w, FIELD_H);
        field(self.d, r, id, form.field(id), form.focus == id, form.bad == Some(id), secret, hint, m);
        self.y += FIELD_H + 6.0;
    }
    /// The footer: `left` at the left edge, the rest at the right, the
    /// last one the main action.
    pub(super) fn footer(&mut self, left: Option<(&str, Act)>, right: &[(&str, Act, Tint)], m: &mut dyn Measure) {
        self.y += 2.0;
        let y = self.y;
        if let Some((label, act)) = left {
            self.d.button(self.x, y, label, Size::L, None, Tint::Clear, act, m);
        }
        let widths: Vec<f32> = right.iter().map(|(l, ..)| Button::new(l, Size::L).width(m)).collect();
        let mut bx = self.x + self.w - widths.iter().sum::<f32>() - ROW_GAP * (right.len().max(1) - 1) as f32;
        for ((label, act, tint), w) in right.iter().zip(widths) {
            self.d.button(bx, y, label, Size::L, None, *tint, act.clone(), m);
            bx += w + ROW_GAP;
        }
        self.y += Size::L.height();
    }
}

fn form(c: &mut Col, f: &Form, free: bool, m: &mut dyn Measure) {
    let acc = c.d.acc;
    if f.whole {
        c.header(Icon::Table, acc, "Разметить диск", &f.about, m);
        c.label("Таблица разделов");
        c.segs("table", &TABLES, f.table, |i| Act::Choose(Choice::Table(i)), m);
        let h = c.d.ink2();
        c.hint(f.table_hint(), h, m);
    } else {
        c.header(if free { Icon::Plus } else { Icon::Eraser }, acc, if free { "Создать раздел" } else { "Форматировать том" }, &f.about, m);
    }
    c.label("Имя тома");
    c.field(f, FieldId::Name, false, "Имя", m);
    match f.name_problem() {
        Some(p) => {
            let red = c.d.danger();
            c.hint(&p, red, m);
        }
        None => c.y += GAP - 6.0,
    }
    c.label("Тип");
    let labels: Vec<&str> = FS.iter().map(|(_, l)| *l).collect();
    c.segs("fs", &labels, f.fs, |i| Act::Choose(Choice::Fs(i)), m);
    let h = c.d.ink2();
    c.hint(f.fs_hint(), h, m);
    let erase = format!("Записать нули по всему тому. Медленно: {}.", if f.slow { "около суток" } else { "около часа" });
    c.option("Затереть данные", &erase, f.erase, Toggle::Erase, None, m);
    c.option("Зашифровать", "LUKS: без пароля данные не прочитать.", f.encrypt, Toggle::Encrypt, None, m);
    if f.encrypt {
        c.y -= GAP;
        c.field(f, FieldId::Pass, true, "Пароль для тома", m);
        c.y += GAP - 6.0;
    }
    let pri = Tint::Accent(acc[1]);
    c.footer(None, &[("Отмена", Act::SheetCancel, Tint::Clear), ("Далее", Act::SheetNext, pri)], m);
}

fn confirm(c: &mut Col, f: &Form, m: &mut dyn Measure) {
    let red = [Color::hex(0xF28C9C), c.d.danger()];
    let mut about = match (f.whole, f.table_kind()) {
        (true, Some(t)) => format!("Новая таблица {} · «{}»", words::table(Some(&t)), f.name.text().trim()),
        _ => format!("Новый тип {} · «{}»", FS[f.fs].1, f.name.text().trim()),
    };
    if f.encrypt {
        about.push_str(" · зашифрован");
    }
    c.header(Icon::Alert, red, &format!("Стереть {}?", f.what), &about, m);
    c.para(&format!("{} Всё на {} удалится без возможности восстановления.", f.data, if f.whole { "диске" } else { "томе" }), m);
    let danger = Tint::Accent(c.d.danger());
    let go = if f.whole { "Разметить" } else { "Форматировать" };
    c.footer(Some(("Назад", Act::SheetBack)), &[("Отмена", Act::SheetCancel, Tint::Clear), (go, Act::SheetNext, danger)], m);
}

fn smart(c: &mut Col, f: &Frame, drive: &nova_disks::ObjectId, m: &mut dyn Measure) {
    let Some(d) = f.snap.drive(drive) else { return };
    let h = d.health.clone().unwrap_or_default();
    let ok = !(h.failing || !h.warnings.is_empty() || h.bad_sectors.unwrap_or(0) > 0);
    let fill = if ok { c.d.success() } else { [Color::hex(0xF5C27A), c.d.theme.accent.warning] };
    let log = if h.kind == Some(HealthKind::Nvme) { "журнал NVMe" } else { "SMART" };
    c.header(Icon::Pulse, fill, if ok { "Диск исправен" } else { "Диск сообщает о проблемах" }, &format!("{} · {log}", f.aliases.display(d)), m);
    let mut rows: Vec<(&str, String)> = Vec::new();
    if let Some(t) = h.temperature_c {
        rows.push(("Температура", format!("{} °C", t.round() as i64)));
    }
    if let Some(hours) = h.power_on_hours {
        rows.push(("Время работы", format!("{hours} ч")));
    }
    if let Some(b) = h.bad_sectors {
        rows.push(("Плохих секторов", b.to_string()));
    }
    rows.push(("Предупреждения", if h.warnings.is_empty() { "нет".into() } else { h.warnings.join(", ") }));
    rows.push(("Последний самотест", words::self_test(&h.self_test.status, h.self_test.remaining)));
    let table = RectF::new(c.x, c.y, c.w, rows.len() as f32 * 34.0);
    let bg = if c.d.dark { Color::WHITE.with_alpha(0.08) } else { c.d.gl_sh().with_alpha(0.07) };
    c.d.fill("smart", table, 14.0, bg);
    let (ls, vs) = (c.d.ts(13.0, 400, c.d.ink2()), c.d.ts(13.0, 600, c.d.ink()));
    for (i, (label, value)) in rows.iter().enumerate() {
        let y = table.y + i as f32 * 34.0;
        if i > 0 {
            let line = c.d.p.line;
            c.d.fill("smart-line", RectF::new(table.x, y, table.w, 1.0), 0.0, line);
        }
        c.d.line(table.x + 12.0, y + 8.0, 18.0, *label, ls);
        let vw = m.text_width(value, &vs);
        c.d.line(table.x + table.w - 12.0 - vw, y + 8.0, 18.0, value.clone(), vs);
    }
    c.y += table.h + GAP;
    // One test at a time: the drive refuses another while one runs.
    let start = (h.self_test.status != "inprogress").then_some(("Короткий тест", Act::SelfTest));
    c.footer(start, &[("Закрыть", Act::SheetCancel, Tint::Clear)], m);
}

/// Draw `sheet` hanging from the top of `area`, `k` of the way in.
pub(super) fn sheet(d: &mut D, f: &Frame, sheet: &Sheet, area: RectF, k: f32, m: &mut dyn Measure) {
    let (prims, hits) = (d.out.len(), d.hits.len());
    let x = area.x + ((area.w - WIDTH) / 2.0).round();
    let mut c = Col { d, x: x + PAD.1, w: WIDTH - 2.0 * PAD.1, y: area.y + PAD.0 };
    let acc = c.d.acc;
    let pri = Tint::Accent(acc[1]);
    match sheet {
        Sheet::Format(fm) | Sheet::Partition(fm) => form(&mut c, fm, fm.free.is_some(), m),
        Sheet::Confirm(fm) => confirm(&mut c, fm, m),
        Sheet::Check { about, system, mounted, repair, .. } => {
            c.header(Icon::Wrench, acc, "Проверить файловую систему", about, m);
            let text = if *system {
                "Корень Ubuntu проверяется при следующей загрузке: во время работы его нельзя отмонтировать."
            } else if *mounted {
                "На время проверки том отмонтируется, программы потеряют к нему доступ на несколько минут."
            } else {
                "Проверка только читает том и сообщает об ошибках."
            };
            c.para(text, m);
            if !system {
                c.option("Исправлять найденное", "Иначе только отчёт.", *repair, Toggle::Repair, None, m);
            }
            c.footer(None, &[("Отмена", Act::SheetCancel, Tint::Clear), (if *system { "Проверить при загрузке" } else { "Проверить" }, Act::SheetNext, pri)], m);
        }
        Sheet::Smart { drive } => smart(&mut c, f, drive, m),
        Sheet::Image(s) => super::image::sheet(&mut c, s, m),
        Sheet::Resize(r) => resize::sheet(&mut c, r, m),
        Sheet::Bench(b) => bench::sheet(&mut c, f, b, m),
        Sheet::Rename(r) => rename::sheet(&mut c, r, m),
    }
    let h = c.y + PAD.0 - area.y;
    let top = area.y - (1.0 - k) * 1.1 * h;
    // Everything was laid out at rest; slide it to where it is now.
    let dy = top - area.y;
    if dy.abs() > 0.01 {
        for p in &mut d.out[prims..] {
            shift(p, dy);
        }
        for hit in &mut d.hits[hits..] {
            hit.rect.y += dy;
        }
        if let Some(r) = d.field.as_mut() {
            r.y += dy;
        }
    }
    let panel = RectF::new(x, top - 30.0, WIDTH, h + 30.0);
    // The glass goes under what was drawn on it.
    let content = d.out.split_off(prims);
    d.out.push(Prim::Opacity((k * 2.0).clamp(0.0, 1.0)));
    d.glass("sheet", panel, 24.0, if d.dark { (0.96, 0.93) } else { (0.97, 0.94) });
    d.out.extend(content);
    d.out.push(Prim::Opacity(1.0));
    d.hits.insert(hits, super::Hit { rect: RectF::new(x, top, WIDTH, h), act: Act::Nothing, glass: false });
}

/// Moves a prim down by `dy`.
fn shift(p: &mut Prim, dy: f32) {
    match p {
        Prim::Shadow { frame, .. } => frame.y += dy,
        Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } | Prim::Icon { rect, .. } | Prim::Bitmap { rect, .. } | Prim::Orb { rect, .. } => rect.y += dy,
        Prim::Wallpaper { rect, .. } => rect.y += dy,
        Prim::Text { pos, .. } => pos.1 += dy,
        Prim::Clip(Some(rect)) => rect.y += dy,
        Prim::Content { .. } | Prim::Layers(_) | Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(None) => {}
    }
}
