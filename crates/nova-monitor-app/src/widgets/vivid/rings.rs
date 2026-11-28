// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Пульс системы» — four glowing rings one inside the other (processor,
//! graphics, memory, power) with the processor's share in the middle and
//! a legend — and «Диски · кольца», a ring for each drive.

use super::model::{self, Ring};
use super::super::figure::{self, Figure};
use super::{centred, head, raster, Ctx};
use crate::ui::chart::digest;
use crate::ui::D;
use nova_anim::RectF;
use nova_app::Measure;
use nova_monitor::Snapshot;

#[allow(clippy::too_many_arguments)] // a drawing step: where, the reading and the measure; each is used once
pub fn pulse(d: &mut D, i: usize, r: RectF, body: RectF, s: &Snapshot, cx: &Ctx, m: &mut dyn Measure) {
    let tag = &format!("v{i}");
    let mut rings = model::pulse(s, cx.feed);
    for (j, g) in rings.iter_mut().enumerate() {
        g.share = cx.glide(i, "ring", j, g.share);
    }
    let calm = s.cpu < 0.85 && s.memory.pressure < 0.1;
    let (word, color) = if calm { ("в норме", crate::ui::look::OK) } else { ("под нагрузкой", crate::ui::look::WARN) };
    head(d, r, "Пульс системы", word, Some(color), m);
    // L: the rings above a legend of two columns; M: the rings at the left, the legend beside them.
    let tall = body.h > body.w * 0.6;
    let legend_h = if tall { 2.0 * 26.0 } else { 0.0 };
    let size = (body.h - legend_h - if tall { 8.0 } else { 0.0 }).min(body.w).max(40.0);
    let x = if tall { body.x + (body.w - size) / 2.0 } else { body.x };
    let pic = RectF::new(x, body.y, size, size);
    let width = (size * 0.062).clamp(7.0, 15.0);
    let parts: Vec<(f32, nova_theme::Color, nova_theme::Color)> = rings.iter().map(|g| (g.share, g.colors[0], g.colors[1])).collect();
    let key = digest((tag, "pulse", size as u32), parts.iter().flat_map(|p| [p.0, p.1.r, p.2.r]));
    d.pic(&format!("{tag}-rings"), key, pic, |px, _, k| raster::rings(px, k, &parts, width, width * 0.45));
    let ink = d.ink();
    let ink2 = d.ink2();
    let big = if size > 200.0 { 40.0 } else { 22.0 };
    let figure = crate::words::pct(cx.glide(i, "cpu", 0, s.cpu));
    let word = if size > 140.0 { "процессор" } else { "" };
    // Inside the innermost ring, a little clear of it.
    let hole = size - 2.0 * (4.0 * width + 3.0 * width * 0.45) - 12.0;
    let f = Figure::of(&figure, big, ink).word(word, 11.0, ink2);
    figure::draw(d, pic.x + size / 2.0, pic.y + size / 2.0, hole, &f, m);
    if tall {
        let half = (body.w - 14.0) / 2.0;
        for (j, g) in rings.iter().enumerate() {
            let cell = RectF::new(body.x + (j % 2) as f32 * (half + 14.0), body.y + body.h - legend_h + (j / 2) as f32 * 26.0, half, 22.0);
            legend(d, g, cell, m);
        }
    } else {
        let left = pic.x + size + 16.0;
        let step = (body.h / 4.0).min(28.0);
        let top = body.y + (body.h - 4.0 * step) / 2.0;
        for (j, g) in rings.iter().enumerate() {
            legend(d, g, RectF::new(left, top + j as f32 * step, body.x + body.w - left, step), m);
        }
    }
}

/// A ring's dot, name and value on one line.
fn legend(d: &mut D, g: &Ring, r: RectF, m: &mut dyn Measure) {
    let dot = RectF::new(r.x, r.y + (r.h - 10.0) / 2.0, 10.0, 10.0);
    let id = d.id("dot");
    d.out.extend(nova_paint::recipe::shadows(&id, dot, 5.0, &[(0.0, 8.0, 0.0, g.colors[1].with_alpha(0.8))]));
    d.fill("dot", dot, 5.0, g.colors[0]);
    let (ink, ink2) = (d.ink(), d.ink2());
    let vw = d.line_right(r.x + r.w, r.y, r.h, &g.value, d.ts(12.5, 650, ink), m);
    d.line_cut(dot.x + 18.0, r.y, r.h, g.name, r.w - 18.0 - vw - 8.0, d.ts(12.0, 500, ink2), m);
}

/// A drive's ring is this wide at most, and at least (more drives than
/// fit at that go unshown, said in the corner), logical px.
const DISK_RING: f32 = 76.0;
const DISK_RING_MIN: f32 = 60.0;

#[allow(clippy::too_many_arguments)] // a drawing step: where, the reading and the measure; each is used once
pub fn disks(d: &mut D, i: usize, r: RectF, body: RectF, s: &Snapshot, cx: &Ctx, m: &mut dyn Measure) {
    let tag = &format!("v{i}");
    let drives = model::disks(s);
    let free: u64 = drives.iter().map(|x| x.free).sum();
    let fit = ((body.w + 8.0) / (DISK_RING_MIN + 12.0)).floor().max(1.0) as usize;
    let hidden = drives.len().saturating_sub(fit);
    let corner = if hidden > 0 { format!("свободно {} · ещё {hidden}", nova_words::size(free)) } else { format!("свободно {}", nova_words::size(free)) };
    head(d, r, "Диски", &corner, None, m);
    if drives.is_empty() {
        super::missing(d, body, "дисков не видно", m);
        return;
    }
    let shown = &drives[..drives.len().min(fit)];
    let col = body.w / shown.len() as f32;
    let size = (body.h - 40.0).min(DISK_RING).min(col - 8.0).max(30.0);
    let (ink, ink2) = (d.ink(), d.ink2());
    for (j, drive) in shown.iter().enumerate() {
        let mid = body.x + col * (j as f32 + 0.5);
        let pic = RectF::new(mid - size / 2.0, body.y, size, size);
        let c = drive.colors;
        let share = cx.glide(i, "drive", j, drive.share);
        let ring = (size * 0.12).clamp(6.0, 9.0);
        let key = digest((tag, j, size as u32), [share, c[0].r, c[1].g].into_iter());
        d.pic(&format!("{tag}-d{j}"), key, pic, |px, _, k| raster::rings(px, k, &[(share, c[0], c[1])], ring, 0.0));
        let pct = format!("{}%", (share * 100.0).round() as i64);
        let f = Figure { weight: 750, ..Figure::of(&pct, if size > 60.0 { 17.0 } else { 14.0 }, ink) };
        figure::draw(d, mid, pic.y + size / 2.0, size - 2.0 * ring - 8.0, &f, m);
        let name = m.ellipsize(&drive.name, col - 6.0, &d.ts(12.0, 600, ink));
        centred(d, mid, pic.y + size + 4.0, 18.0, &name, d.ts(12.0, 600, ink), m);
        centred(d, mid, pic.y + size + 20.0, 16.0, &nova_words::size(drive.free), d.ts(10.5, 500, ink2), m);
    }
}
