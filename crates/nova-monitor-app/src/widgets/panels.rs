// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What is drawn over and under the widgets while they are arranged: a
//! widget's menu (its sizes, «Открыть «Мониторинг»», «Убрать») beside it on
//! a right click, the gallery that adds them, in two columns where there is
//! room («Готово» closes it; at the right edge until it is dragged aside by
//! its glass), and the desk's grid under a widget being dragged.

use super::cells::Cells;
use super::layout::{Kind, Layout, Placed, BOTTOM, SIDE, TOP};
use super::paint::glass;
use super::Act;
use crate::ui::{self, look, D};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::{PlateStyle, Tint};
use nova_theme::Color;

const MENU_W: f32 = 196.0;
const ROW: f32 = 34.0;
/// A column of the gallery, and the room around and between columns.
const COLUMN_W: f32 = 308.0;
const EDGE: f32 = 18.0;
const ITEM: f32 = 54.0;
/// An output this wide or wider shows the gallery in two columns.
const TWO_COLUMNS: f32 = 1400.0;

/// The gallery's columns on an output `out` big.
fn columns(out: (f32, f32)) -> usize {
    if out.0 >= TWO_COLUMNS { 2 } else { 1 }
}

/// How wide the gallery is on an output `out` big.
pub fn gallery_w(out: (f32, f32)) -> f32 {
    let n = columns(out) as f32;
    2.0 * EDGE + n * COLUMN_W + (n - 1.0) * 10.0
}

/// The gallery on an output `out` big, its left edge at `x` (none: at the
/// right edge), kept on the output.
pub fn gallery_rect(out: (f32, f32), x: Option<f32>) -> RectF {
    let head = 104.0;
    let rows = Kind::ALL.len().div_ceil(columns(out));
    let h = (head + rows as f32 * (ITEM + 8.0) + 12.0).min(out.1 - TOP - BOTTOM);
    let gw = gallery_w(out);
    let right = out.0 - SIDE - gw;
    RectF::new(x.unwrap_or(right).clamp(SIDE.min(right), right.max(SIDE)), TOP, gw, h)
}

/// Widget `i`'s menu, beside it where there is room; its places go to `hits`.
pub fn menu(d: &mut D, i: usize, w: &Placed, out: (f32, f32), hits: &mut Vec<(RectF, Act)>, m: &mut dyn Measure) {
    let r = w.rect();
    let sizes = w.kind.sizes();
    let seg_h = if sizes.len() > 1 { ROW + 8.0 } else { 0.0 };
    let h = 12.0 + seg_h + 2.0 * ROW + 12.0;
    let x = if r.x + r.w + 12.0 + MENU_W <= out.0 - SIDE { r.x + r.w + 12.0 } else { (r.x - 12.0 - MENU_W).max(SIDE) };
    let p = RectF::new(x, r.y.min(out.1 - BOTTOM - h).max(TOP), MENU_W, h);
    glass(d, "menu", p, out);
    hits.push((p, Act::Nothing));
    // The sizes it comes in, one segment each; none for a widget of one size.
    let (ink, ink2) = (d.ink(), d.ink2());
    let seg = RectF::new(p.x + 12.0, p.y + 12.0, p.w - 24.0, ROW);
    let track = d.track();
    if seg_h > 0.0 {
        d.fill("sizes", seg, ROW / 2.0, track);
    }
    let cw = seg.w / sizes.len() as f32;
    for (j, &s) in sizes.iter().enumerate().filter(|_| seg_h > 0.0) {
        let c = RectF::new(seg.x + j as f32 * cw, seg.y, cw, ROW);
        if s == w.size {
            let on = if d.dark { look::CPU[1].with_alpha(0.55) } else { look::CPU[0].with_alpha(0.8) };
            d.fill("size-on", RectF::new(c.x + 3.0, c.y + 3.0, c.w - 6.0, c.h - 6.0), (ROW - 6.0) / 2.0, on);
        }
        let st = d.ts(13.0, if s == w.size { 700 } else { 500 }, if s == w.size { ink } else { ink2 });
        let tw = m.text_width(s.letter(), &st);
        d.line(c.x + (c.w - tw) / 2.0, c.y, ROW, s.letter(), st);
        hits.push((c, Act::Resize(i, s)));
    }
    let mut y = seg.y + seg_h;
    for (label, act, color) in [("Открыть «Мониторинг»", Act::Open(i), ink), ("Убрать со стола", Act::Remove(i), d.hue(look::BAD))] {
        let row = RectF::new(p.x + 6.0, y, p.w - 12.0, ROW);
        if d.hovered(row) {
            let t = d.track();
            d.fill("menu-hover", row, 10.0, t);
        }
        d.line_cut(row.x + 12.0, row.y, ROW, label, row.w - 24.0, d.ts(13.0, 550, color), m);
        hits.push((row, act));
        y += ROW;
    }
}

/// The gallery at `p` ([`gallery_rect`]) on an output `out` big. Its
/// glass (not its rows and button) takes it to be dragged aside.
pub fn gallery(d: &mut D, layout: &Layout, p: RectF, out: (f32, f32), hits: &mut Vec<(RectF, Act)>, m: &mut dyn Measure) {
    let head = 104.0;
    let rows = Kind::ALL.len().div_ceil(columns(out));
    glass(d, "gallery", p, out);
    hits.push((p, Act::Gallery));
    // A grip at the top: it moves.
    let grip = d.ink2().with_alpha(0.45);
    d.fill("gallery-grip", RectF::new(p.x + (p.w - 44.0) / 2.0, p.y + 7.0, 44.0, 5.0), 2.5, grip);
    let (ink, ink2) = (d.ink(), d.ink2());
    let (x, right) = (p.x + EDGE, p.x + p.w - EDGE);
    d.line(x, p.y + 18.0, 26.0, "Виджеты", d.ts(17.0, 700, ink));
    let bw = d.button_w("Готово", false, m);
    let b = d.button(right - bw, p.y + 16.0, "Готово", None, Tint::Accent(look::CPU[1]), ui::Act::Nothing, None, m);
    hits.push((b, Act::Done));
    let hint = "Нажми, чтобы добавить; перетащи по столу. Правый клик — размер. Галерею двигают за стекло. Обновляются, только пока стол на экране.";
    let under = d.wrap(x, p.y + 50.0, right - x, hint, d.ts(11.5, 450, ink2), m);
    let top = (p.y + head).max(under + 10.0);
    let track = d.track();
    for (n, kind) in Kind::ALL.into_iter().enumerate() {
        let (col, line) = (n / rows, n % rows);
        let y = top + line as f32 * (ITEM + 8.0);
        if y + ITEM > p.y + p.h - 8.0 {
            continue;
        }
        let row = RectF::new(x + col as f32 * (COLUMN_W + 10.0), y, COLUMN_W, ITEM);
        let here = layout.has(kind);
        let base = if d.hovered(row) && !here { track.with_alpha(track.a * 2.0) } else { track };
        d.fill("item", row, 14.0, base);
        let dot = RectF::new(row.x + 12.0, row.y + (ITEM - 30.0) / 2.0, 30.0, 30.0);
        let colors = colors(kind);
        d.plate("item-dot", dot, nova_paint::PlateStyle::fill(15.0, colors[0], colors[1]));
        let tx = dot.x + dot.w + 12.0;
        let state = if here { "на столе" } else { "+" };
        let sc = if here { ink2 } else if d.dark { look::CPU[0] } else { look::CPU[1] };
        let sw = d.line_right(row.x + row.w - 12.0, row.y, ITEM, state, d.ts(if here { 11.5 } else { 18.0 }, 600, sc), m);
        let tw = row.x + row.w - 12.0 - sw - 10.0 - tx;
        d.line_cut(tx, row.y + 8.0, 20.0, kind.name(), tw, d.ts(13.0, 650, ink), m);
        d.line_cut(tx, row.y + 27.0, 18.0, kind.about(), tw, d.ts(11.0, 450, ink2), m);
        if !here {
            hits.push((row, Act::Add(kind)));
        }
    }
}

fn colors(kind: Kind) -> look::Pair {
    match kind {
        Kind::Cpu => look::CPU,
        Kind::Gpu => look::GPU,
        Kind::Power => look::POWER,
        Kind::Memory => look::MEMORY,
        Kind::Net => look::NET,
        Kind::Temps => look::TEMP,
        Kind::Busiest => look::kind(nova_monitor::procs::Kind::Agent),
        Kind::Disks => look::DISK,
        Kind::Journal => [look::WARN, look::BAD],
        Kind::Pulse => [look::CPU[0], look::POWER[1]],
        Kind::Cores => look::CPU,
        Kind::Wave => [look::NET[0], look::CPU[1]],
        Kind::Gauge => [look::NET[1], look::BAD],
        Kind::Fans => look::MEMORY,
        Kind::Liquid => look::POWER,
        Kind::Clock => [look::NET[0], look::DISK[1]],
        Kind::Agents => [nova_theme::Color::hex(0xFFE3D3), nova_theme::Color::hex(0xE58F73)],
        Kind::Week => [look::CPU[1], look::POWER[1]],
        Kind::Rings => look::DISK,
        Kind::Memmap => [look::NET[1], look::CPU[1]],
    }
}

/// The desk's grid while a widget is dragged: each cell faint, the place
/// it will land (`landing`) lit.
pub fn grid(d: &mut D, cells: Cells, landing: Option<RectF>) {
    let (line, fill) = if d.dark {
        (Color::WHITE.with_alpha(0.16), Color::WHITE.with_alpha(0.04))
    } else {
        (d.ink().with_alpha(0.14), d.ink().with_alpha(0.03))
    };
    for (j, r) in cells.rects().enumerate() {
        let style = PlateStyle { ring: line, ring_w: 1.0, ..PlateStyle::fill(GRID_RADIUS, fill, fill) };
        d.plate(if j == 0 { "grid-cell" } else { "grid-cells" }, r, style);
    }
    if let Some(r) = landing {
        let lit = d.hue(look::CPU[1]);
        let style = PlateStyle { ring: lit.with_alpha(0.85), ring_w: 2.0, ..PlateStyle::fill(GRID_RADIUS, lit.with_alpha(0.18), lit.with_alpha(0.10)) };
        d.plate("grid-landing", r, style);
    }
}

/// A cell's corners: a widget's glass.
const GRID_RADIUS: f32 = crate::ui::g::RADIUS;
