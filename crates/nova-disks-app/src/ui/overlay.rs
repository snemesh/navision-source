// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What lies over the body: the scrim and the sheet, the drive's «⋯» menu
//! (`.menu`) and the message at the bottom (`.toast`), each fading and
//! sliding by its spring.

use super::{sheet, Act, Frame, Hit, D};
use crate::model::actions::{self, MenuItem};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::toast as pill;
use nova_paint::{Icon, Prim};
use nova_theme::Color;

const MENU_W: f32 = 252.0;
const MENU_ROW: f32 = 36.0;

fn item(i: MenuItem) -> (Icon, &'static str) {
    match i {
        MenuItem::RenameDrive => (Icon::Edit, "Переименовать диск…"),
        MenuItem::FormatDisk => (Icon::Eraser, "Форматировать диск…"),
        MenuItem::MakeImage => (Icon::Image, "Создать образ диска…"),
        MenuItem::Restore => (Icon::Restore, "Восстановить из образа…"),
        MenuItem::Bench => (Icon::Gauge, "Тест скорости…"),
        MenuItem::Smart => (Icon::Pulse, "Данные SMART…"),
        MenuItem::SelfTest => (Icon::Play, "Короткий самотест"),
        MenuItem::Eject => (Icon::Eject, "Извлечь"),
        MenuItem::PowerOff => (Icon::Power, "Выключить питание"),
        MenuItem::PartImage => (Icon::Image, "Создать образ раздела…"),
        MenuItem::PartRestore => (Icon::Restore, "Восстановить раздел из образа…"),
        MenuItem::Detach => (Icon::Eject, "Отключить образ"),
    }
}

pub(super) fn overlays(d: &mut D, f: &Frame, area: RectF, m: &mut dyn Measure) {
    let sk = f.motion.sheet.value();
    if let Some(s) = f.sheet.filter(|_| sk > 0.001) {
        let scrim = if d.dark { Color::rgba(0.0, 0.0, 0.0, 0.35) } else { Color::rgba(20.0 / 255.0, 22.0 / 255.0, 48.0 / 255.0, 0.18) };
        d.fill("scrim", area, 0.0, scrim.with_alpha(scrim.a * sk.clamp(0.0, 1.0)));
        d.hit(area, Act::Dismiss);
        sheet::sheet(d, f, s, area, sk, m);
    }
    let mk = f.motion.menu.value();
    if mk > 0.001 {
        menu(d, f, area, mk, m);
    }
    let tk = f.motion.toast.value();
    if let Some(t) = f.toast.filter(|_| tk > 0.001) {
        toast(d, t, area, tk, m);
    }
}

fn menu(d: &mut D, f: &Frame, area: RectF, k: f32, m: &mut dyn Measure) {
    let Some(shown) = f.shown else { return };
    let Some(more) = d.hits.iter().rev().find(|h| h.act == Act::More).map(|h| h.rect) else { return };
    let mut groups = actions::menu(f.snap, shown.drive, shown.image);
    groups.extend(shown.part().map(|p| crate::model::images::part_lines(f.snap, p, shown.image)).filter(|g| !g.is_empty()));
    let rows: usize = groups.iter().map(Vec::len).sum();
    let h = 12.0 + rows as f32 * (MENU_ROW + 1.0) + (groups.len().saturating_sub(1)) as f32 * 9.0;
    let y = more.y + more.h + 6.0 - (1.0 - k) * 6.0;
    // As wide as its longest line with its note, never under the kit's 252.
    let (ls, ns) = (d.ts(13.5, 500, d.ink()), d.ts(12.0, 400, d.ink2()));
    let need = groups.iter().flatten().map(|&(it, _, note)| 12.0 + 36.0 + m.text_width(item(it).1, &ls) + if note.is_empty() { 0.0 } else { 16.0 + m.text_width(note, &ns) } + 10.0).fold(MENU_W, f32::max);
    let w = need.min(area.w - 16.0);
    let r = RectF::new((more.x + more.w - w).max(area.x + 8.0), y, w, h);
    if f.menu {
        d.hits.push(Hit { rect: area, act: Act::Dismiss, glass: false });
    }
    let hits = d.hits.len();
    d.out.push(Prim::Opacity(k.clamp(0.0, 1.0)));
    d.glass("menu", r, 18.0, if d.dark { (0.96, 0.93) } else { (0.97, 0.94) });
    d.hit(r, Act::Nothing);
    let mut cy = r.y + 6.0;
    for (gi, group) in groups.iter().enumerate() {
        if gi > 0 {
            let line = d.p.line;
            d.fill("menu-hr", RectF::new(r.x + 14.0, cy + 4.0, r.w - 28.0, 1.0), 0.0, line);
            cy += 9.0;
        }
        for &(it, live, note) in group {
            let row = RectF::new(r.x + 6.0, cy, r.w - 12.0, MENU_ROW);
            if live && d.hovered(row) {
                let c = d.row_tint(false);
                d.fill("menu-row", row, 12.0, c);
            }
            let (icon, label) = item(it);
            let ic = if live { d.ink2() } else { d.ink2().with_alpha(0.55) };
            d.icon(RectF::new(row.x + 10.0, row.y + 10.0, 16.0, 16.0), icon, ic);
            let ns = d.ts(12.0, 400, d.ink2());
            let nw = if note.is_empty() { 0.0 } else { m.text_width(note, &ns) + 10.0 };
            let ls = d.ts(13.5, 500, if live { d.ink() } else { d.ink3() });
            let l = m.ellipsize(label, row.w - 36.0 - 10.0 - nw, &ls);
            d.line(row.x + 36.0, row.y, MENU_ROW, l, ls);
            if !note.is_empty() {
                d.line(row.x + row.w - 10.0 - nw + 10.0, row.y, MENU_ROW, note, ns);
            }
            d.hit(row, if live { Act::Menu(it) } else { Act::Why(crate::model::why::menu(it, shown.drive, shown.image)) });
            cy += MENU_ROW + 1.0;
        }
    }
    d.out.push(Prim::Opacity(1.0));
    // While it closes it takes no clicks.
    if !f.menu {
        d.hits.truncate(hits);
    }
}

/// The side of a toast's sign.
const SIGN: f32 = 22.0;

fn toast(d: &mut D, msg: &crate::toast::Toast, area: RectF, k: f32, m: &mut dyn Measure) {
    let (text, failed) = (msg.text.as_str(), msg.failed);
    let st = d.ts(pill::SIZE, pill::WEIGHT, d.ink());
    // Its sign before the text; it slides up the last 12 px as it comes.
    let mut t = pill::lay(text, area, 18.0, SIGN + 8.0, &st, m);
    t.rect.y += (1.0 - k) * 12.0;
    let r = t.rect;
    d.out.push(Prim::Opacity(k.clamp(0.0, 1.0)));
    d.glass("toast", r, t.radius(), if d.dark { (0.96, 0.93) } else { (0.97, 0.94) });
    let (fill, icon) = match (failed, msg.why) {
        (true, _) => ([Color::hex(0xF28C9C), d.danger()], Icon::Alert),
        (false, true) => ([d.ink3(), d.ink2()], Icon::Lock),
        (false, false) => (d.acc, Icon::Check),
    };
    d.ico_on(t.sign(SIGN), fill, icon, 12.0);
    d.line(t.text_x, r.y, r.h, t.text, st);
    d.out.push(Prim::Opacity(1.0));
}
