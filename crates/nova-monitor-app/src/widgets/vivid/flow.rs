// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Things that flow: «Сеть · волна» — the last minute received above the
//! middle line and sent below it, mirrored — and «Энергия · шар», the
//! processor's watts as liquid in a glass ball, its surface rolling.

use super::super::figure::{self, Figure};
use super::{head, missing, raster, Ctx};
use crate::feed::MINUTE;
use crate::ui::chart::digest;
use crate::ui::look;
use crate::ui::D;
use nova_anim::RectF;
use nova_app::Measure;
use nova_monitor::Snapshot;
use nova_theme::Color;

/// The lowest top of the wave's scale, bytes a second: an idle link
/// draws a quiet line, not noise blown up to the full height.
const QUIET: f32 = 64_000.0;

#[allow(clippy::too_many_arguments)] // a drawing step: where, the reading and the measure; each is used once
pub fn wave(d: &mut D, i: usize, r: RectF, body: RectF, s: &Snapshot, cx: &Ctx, m: &mut dyn Measure) {
    let (tag, feed) = (&format!("v{i}"), cx.feed);
    let Some(link) = s.links.iter().find(|l| l.main).or(s.links.first()) else {
        head(d, r, "Сеть", "", None, m);
        missing(d, body, "нет адаптеров", m);
        return;
    };
    let title = if link.wireless { "Сеть · Wi‑Fi" } else { "Сеть · кабель" };
    head(d, r, title, "", None, m);
    // The corner: ↓ received ↑ sent, each in its colour.
    let right = r.x + r.w - super::PAD;
    let up = format!("↑ {}", nova_words::rate(link.up_rate));
    let down = format!("↓ {}", nova_words::rate(link.down));
    let uw = d.line_right(right, r.y + 12.0, 18.0, &up, d.ts(12.0, 650, d.hue(look::CPU[0])), m);
    d.line_right(right - uw - 10.0, r.y + 12.0, 18.0, &down, d.ts(12.0, 650, d.hue(look::NET[1])), m);
    let downs: Vec<f32> = feed.down.values().collect();
    let ups: Vec<f32> = feed.up.values().collect();
    let hi_down = (feed.down.max() * 1.15).max(QUIET);
    let hi_up = (feed.up.max() * 1.15).max(QUIET);
    // The newest reading slides in from the right, the scale glides.
    let slide = cx.slide();
    let (hi_down, hi_up) = (cx.glide(i, "wave-hi", 0, hi_down), cx.glide(i, "wave-hi", 1, hi_up));
    let key = digest((tag, "wave"), downs.iter().chain(&ups).copied().chain([hi_down, hi_up, slide]));
    let (dc, uc) = ([Color::hex(0x7CE3F5), look::NET[1]], [look::CPU[0], Color::hex(0xA890F2)]);
    d.pic(&format!("{tag}-wave"), key, body, |w, h, k| raster::wave(w, h, k, (&downs, hi_down, dc), (&ups, hi_up, uc), MINUTE, 1.0 - slide));
}

/// Watts a full ball stands for: as a full ring of the pulse.
const FULL: f32 = 250.0;
/// How fast the surface rolls, turns a second.
const ROLL: f32 = 0.22;

#[allow(clippy::too_many_arguments)] // a drawing step: where, the reading, the time and the measure; each is used once
pub fn liquid(d: &mut D, i: usize, r: RectF, body: RectF, s: &Snapshot, cx: &Ctx, m: &mut dyn Measure) {
    let tag = &format!("v{i}");
    let Some(p) = s.power else {
        head(d, r, "Энергия", "", None, m);
        missing(d, body, "счётчики энергии читает только root", m);
        return;
    };
    let corner = cx.feed.peak_power().map_or(String::new(), |w| format!("пик {}", crate::words::watts(w)));
    head(d, r, "Энергия", &corner, None, m);
    let size = body.w.min(body.h).max(40.0);
    let pic = RectF::new(body.x + (body.w - size) / 2.0, body.y + (body.h - size) / 2.0, size, size);
    let watts = cx.glide(i, "watts", 0, p.package);
    let level = (watts / FULL).clamp(0.0, 1.0);
    let phase = (cx.phase * ROLL).fract();
    let colors = [Color::hex(0xFFD6A8), look::POWER[1]];
    let rim = Color::hex(0xFFD6A8).with_alpha(0.4);
    // The surface rolls on every frame, and the key with it.
    let key = digest((tag, "liquid"), [level, phase].into_iter());
    d.pic(&format!("{tag}-liquid"), key, pic, |px, _, k| raster::liquid(px, k, 0.08 + level * 0.84, phase, colors, rim));
    // White on the dark theme; on the light one the glass above a low
    // liquid is light, so the ink reads, over the orange liquid too.
    let (figure, word) = if d.dark { (Color::WHITE, Color::hex(0xFFE7CF)) } else { (d.ink(), d.ink()) };
    let watts = format!("{} Вт", crate::words::watts_figure(watts));
    let f = Figure::of(&watts, 32.0, figure).word("сейчас", 11.0, word);
    figure::draw(d, pic.x + size / 2.0, pic.y + size / 2.0, size * 0.8, &f, m);
}
