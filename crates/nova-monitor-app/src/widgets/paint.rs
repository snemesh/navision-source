// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A widget on the desktop: the wallpaper under it blurred as glass, its
//! [`Card`] laid out for its size (S the reading, M the reading with its
//! chart or list beside, L all of it), and while the gallery is open a ×
//! to take it away.

use super::figure::{self, Figure};
use super::card::{Card, Hero, Row};
use super::layout::{Placed, Size};
use crate::ui::chart::{self, digest};
use crate::ui::D;
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::{Prim, WallpaperLook};

/// Inside a widget, logical px.
const PAD: f32 = 16.0;
const HEAD: f32 = 30.0;

/// Glass at `r`: the output's wallpaper (as the desktop draws it, still),
/// cut to `r`, then the frosted plate over it. `out` is the output's size.
pub fn glass(d: &mut D, tag: &str, r: RectF, out: (f32, f32)) {
    let look = WallpaperLook::of(d.theme.chosen_wallpaper(), d.p.wallpaper_base, if d.dark { nova_theme::Mode::Dark } else { nova_theme::Mode::Light });
    let id = d.id(tag);
    d.out.push(Prim::Clip(Some(r)));
    d.out.push(Prim::Wallpaper { id, rect: RectF::new(0.0, 0.0, out.0, out.1), radius: 0.0, look });
    d.out.push(Prim::Clip(None));
    d.tile(tag, r);
}

/// Widget `i`, placed `w`, saying `card` (`None`: not read yet).
pub fn widget(d: &mut D, i: usize, w: &Placed, card: Option<&Card>, out: (f32, f32), m: &mut dyn Measure) {
    let r = w.rect();
    glass(d, &format!("w{i}"), r, out);
    let Some(c) = card else {
        let ink2 = d.ink2();
        d.line(r.x + PAD, r.y + PAD, 18.0, "читаю…", d.ts(12.0, 500, ink2));
        return;
    };
    head(d, c, r, m);
    let body = RectF::new(r.x + PAD, r.y + HEAD + 8.0, r.w - 2.0 * PAD, r.h - HEAD - 8.0 - PAD);
    match w.size {
        Size::S => {
            let chart_h = if c.chart.is_empty() || matches!(c.hero, Hero::Ring { .. }) { 0.0 } else { 34.0 };
            hero(d, i, c, RectF { h: body.h - chart_h, ..body }, m);
            if chart_h > 0.0 {
                lines(d, i, c, RectF::new(body.x, body.y + body.h - chart_h, body.w, chart_h));
            }
        }
        Size::M | Size::W => {
            let side = RectF { w: body.h.min(body.w * 0.42), ..body };
            hero(d, i, c, side, m);
            let rest = RectF::new(side.x + side.w + 14.0, body.y, body.w - side.w - 14.0, body.h);
            if c.chart.is_empty() {
                // Beside the reading, level with it.
                let (step, fit) = row_fit(c, rest.h);
                let used = (fit.min(c.rows.len()) as f32 * step - 4.0).max(0.0);
                rows(d, c, RectF { y: rest.y + (rest.h - used) / 2.0, ..rest }, m);
            } else {
                let rows_h = (c.rows.len().min(2) as f32) * 22.0;
                lines(d, i, c, RectF { h: rest.h - rows_h - 4.0, ..rest });
                rows(d, c, RectF { y: rest.y + rest.h - rows_h, h: rows_h, ..rest }, m);
            }
        }
        Size::L => {
            let top = RectF { h: (body.h * 0.46).min(170.0), ..body };
            let side = RectF { w: top.h.min(top.w * 0.42), ..top };
            hero(d, i, c, side, m);
            let right = RectF::new(side.x + side.w + 14.0, top.y, top.w - side.w - 14.0, top.h);
            if !c.chart.is_empty() {
                lines(d, i, c, right);
            }
            rows(d, c, RectF::new(body.x, top.y + top.h + 12.0, body.w, body.h - top.h - 12.0), m);
        }
    }
}

fn head(d: &mut D, c: &Card, r: RectF, m: &mut dyn Measure) {
    let (ink, ink2) = (d.ink(), d.ink2());
    let right = r.x + r.w - PAD;
    let color = c.corner_color.map_or(ink2, |col| d.hue(col));
    let cw = if c.corner.is_empty() { 0.0 } else { d.line_right(right, r.y + 12.0, 18.0, &c.corner, d.ts(12.0, 600, color), m) + 10.0 };
    d.line_cut(r.x + PAD, r.y + 12.0, 18.0, c.title, r.w - 2.0 * PAD - cw, d.ts(12.5, 650, ink), m);
}

/// The big reading, centred in `r`.
fn hero(d: &mut D, i: usize, c: &Card, r: RectF, m: &mut dyn Measure) {
    let (ink, ink2) = (d.ink(), d.ink2());
    match &c.hero {
        Hero::Ring { share, figure, word, colors } => {
            let size = r.w.min(r.h).max(40.0);
            let rect = RectF::new(r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0, size, size);
            let track = d.track();
            let tag = format!("w{i}-ring");
            let key = digest((tag.as_str(), (share * 1000.0) as u32, size as u32), colors.iter().chain([&track]).flat_map(|c| [c.r, c.g, c.b, c.a]));
            let width = (size * 0.09).clamp(8.0, 12.0);
            d.pic(&tag, key, rect, |w, _, k| chart::ring(w, k, *share, colors[0], colors[1], track, width));
            let room = size - 2.0 * width - 14.0;
            let f = Figure::of(figure, if size < 120.0 { 24.0 } else { 30.0 }, ink).word(word, 11.0, ink2);
            figure::draw(d, rect.x + size / 2.0, rect.y + size / 2.0, room, &f, m);
        }
        Hero::Figure { value, unit, colors } => {
            // Centred as the rings' figures (figure.rs): the reading big, its
            // own unit small after it, what it is under it.
            let ws = d.ts(12.0, 500, ink2);
            let word = m.ellipsize(unit, r.w, &ws);
            let f = Figure::of(value, if r.w < 150.0 { 34.0 } else { 40.0 }, d.hue(colors[1])).word(&word, 12.0, ink2);
            figure::draw(d, r.x + r.w / 2.0, r.y + r.h / 2.0, r.w, &f, m);
        }
        Hero::Missing(why) => {
            d.wrap(r.x, r.y + 4.0, r.w, why, d.ts(12.0, 500, ink2), m);
        }
    }
}

/// The card's chart over `r`.
fn lines(d: &mut D, i: usize, c: &Card, r: RectF) {
    if r.h < 16.0 || r.w < 16.0 {
        return;
    }
    let tag = format!("w{i}-chart");
    let key = digest(tag.as_str(), c.chart.iter().flat_map(|l| l.values.iter().copied().chain([l.hi, f32::NAN])));
    let chart = c.chart.clone();
    d.pic(&tag, key, r, |w, h, k| chart::area(w, h, k, &chart));
}

/// The card's rows from the top of `r`, as many as fit.
fn rows(d: &mut D, c: &Card, r: RectF, m: &mut dyn Measure) {
    let (step, fit) = row_fit(c, r.h);
    for (j, row) in c.rows.iter().take(fit).enumerate() {
        row_at(d, row, RectF::new(r.x, r.y + j as f32 * step, r.w, step), m);
    }
}

/// A row's height on `c`, and how many fit in `h`.
fn row_fit(c: &Card, h: f32) -> (f32, usize) {
    let step = if c.rows.iter().any(|row| row.share.is_some()) { 28.0 } else { 22.0 };
    (step, ((h + 4.0) / step).floor().max(0.0) as usize)
}

fn row_at(d: &mut D, row: &Row, r: RectF, m: &mut dyn Measure) {
    let (ink, ink2) = (d.ink(), d.ink2());
    let vs = d.ts(12.0, 650, if row.share.is_some() { d.hue(row.color) } else { ink });
    let vw = m.text_width(&row.value, &vs).min(r.w * 0.62);
    let value = m.ellipsize(&row.value, vw, &vs);
    d.line_right(r.x + r.w, r.y, 18.0, &value, vs, m);
    d.line_cut(r.x, r.y, 18.0, &row.label, r.w - vw - 10.0, d.ts(12.0, 500, ink2), m);
    if let Some(share) = row.share {
        d.bar(RectF::new(r.x, r.y + 20.0, r.w, 4.0), share, [row.color.with_alpha(0.7), row.color]);
    }
}

/// Where the × of widget `r` stands: over its top left corner.
pub fn remover_rect(r: RectF) -> RectF {
    RectF::new(r.x - 8.0, r.y - 8.0, 24.0, 24.0)
}

/// The × that takes widget `r` away while the gallery is open.
pub fn remover(d: &mut D, r: RectF, m: &mut dyn Measure) -> RectF {
    let b = remover_rect(r);
    let bg = if d.dark { d.p.solid_window } else { nova_theme::Color::WHITE };
    d.fill("remove", b, 12.0, bg.with_alpha(0.95));
    let ink = d.ink();
    let st = d.ts(14.0, 600, ink);
    let w = m.text_width("×", &st);
    d.line(b.x + (24.0 - w) / 2.0, b.y + 1.0, 22.0, "×", st);
    b
}
