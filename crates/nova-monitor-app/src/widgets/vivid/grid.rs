// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Cells in a grid: «Ядра» — a bar for each thread of the processor,
//! violet when calm, rose when busy, orange when hot — and «Нагрузка за
//! неделю», the week's hours as a heat map from deep blue to orange.

use super::{head, Ctx};
use crate::ui::look;
use crate::ui::D;
use nova_anim::RectF;
use nova_app::Measure;
use nova_monitor::Snapshot;
use nova_paint::PlateStyle;
use nova_theme::Color;

/// A thread's bar colours by how busy it is, and whether it glows.
fn core_look(v: f32) -> (look::Pair, bool) {
    if v > 0.75 {
        (look::POWER, true)
    } else if v > 0.45 {
        (look::GPU, false)
    } else {
        (look::CPU, false)
    }
}

#[allow(clippy::too_many_arguments)] // a drawing step: where, the reading and the measure; each is used once
pub fn cores(d: &mut D, i: usize, r: RectF, body: RectF, s: &Snapshot, cx: &Ctx, m: &mut dyn Measure) {
    let corner = s.ghz.map_or(String::new(), crate::words::ghz);
    head(d, r, &format!("Ядра · {}", crate::words::threads(s.threads.len())), &corner, None, m);
    let n = s.threads.len();
    if n == 0 {
        super::missing(d, body, "процессор не говорит о потоках", m);
        return;
    }
    let gap = if body.w / n as f32 > 8.0 { 3.0 } else { 1.5 };
    let bw = ((body.w - gap * (n - 1) as f32) / n as f32).max(1.0);
    let bars_h = body.h - 8.0;
    let track = d.track();
    for (j, &read) in s.threads.iter().enumerate() {
        let x = body.x + j as f32 * (bw + gap);
        let v = cx.glide(i, "core", j, read.clamp(0.0, 1.0));
        let h = (bars_h * v).max(4.0);
        let bar = RectF::new(x, body.y + bars_h - h, bw, h);
        let (colors, hot) = core_look(v);
        if hot {
            let id = d.id("core-glow");
            d.out.extend(nova_paint::recipe::shadows(&id, bar, 3.0, &[(0.0, 10.0, 0.0, colors[1].with_alpha(0.55))]));
        }
        d.plate("core", bar, PlateStyle::fill((bw / 2.0).min(3.0), colors[0], colors[1]));
        let cap = if hot { colors[1] } else { track };
        d.fill("core-cap", RectF::new(x, body.y + body.h - 3.0, bw, 3.0), 1.5, cap);
        // Where its last burst reached, settling after the bar.
        if let Some(peak) = cx.peak(i, "core", j).filter(|p| *p > v + 0.03) {
            let top = body.y + bars_h - bars_h * peak.min(1.0);
            d.fill("core-peak", RectF::new(x, top - 1.0, bw, 2.0), 1.0, core_look(peak).0[1].with_alpha(0.9));
        }
    }
}

/// The heat map's ramp: deep blue, violet, rose, orange.
const HEAT: [u32; 4] = [0x262A5C, 0x5B4BD8, 0xC04FC2, 0xF27F3D];

/// The colour of a load 0..=1 on [`HEAT`].
pub fn heat(v: f32) -> Color {
    let t = v.clamp(0.0, 1.0) * (HEAT.len() - 1) as f32;
    let i = (t.floor() as usize).min(HEAT.len() - 2);
    Color::hex(HEAT[i]).mix(Color::hex(HEAT[i + 1]), t - i as f32)
}

/// «мало ▬ много» ending at `right` in the head of `r`.
fn key(d: &mut D, r: RectF, right: f32, m: &mut dyn Measure) {
    let ink2 = d.ink2();
    let many = d.line_right(right, r.y + 12.0, 18.0, "много", d.ts(11.0, 500, ink2), m);
    let bar = RectF::new(right - many - 8.0 - 64.0, r.y + 17.0, 64.0, 8.0);
    d.plate("week-key", bar, PlateStyle { across: true, ..PlateStyle::fill(4.0, heat(0.0), heat(1.0)) });
    d.line_right(bar.x - 8.0, r.y + 12.0, 18.0, "мало", d.ts(11.0, 500, ink2), m);
}

const DAYS: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];

pub fn week(d: &mut D, r: RectF, body: RectF, cx: &Ctx, m: &mut dyn Measure) {
    // The ramp's key in the corner: «мало ▬ много»; while no hour is
    // known yet (a first start), that the week fills as the machine runs.
    let (ink2, track) = (d.ink2(), d.track());
    let right = r.x + r.w - super::PAD;
    if cx.week.iter().all(Option::is_none) {
        head(d, r, "Нагрузка за неделю · по часам", "копится, пока машина работает", None, m);
    } else {
        head(d, r, "Нагрузка за неделю · по часам", "", None, m);
        key(d, r, right, m);
    }

    let label_w = 22.0;
    let hours_h = 16.0;
    let gap = 3.0;
    let grid = RectF::new(body.x + label_w, body.y, body.w - label_w, body.h - hours_h);
    let cw = (grid.w - 23.0 * gap) / 24.0;
    let ch = ((grid.h - 6.0 * gap) / 7.0).min(cw * 1.2);
    let now = cx.local.slot();
    for (day, name) in DAYS.iter().enumerate() {
        let y = grid.y + day as f32 * (ch + gap);
        d.line(body.x, y, ch, *name, d.ts(10.0, 500, ink2));
        for hour in 0..24 {
            let slot = day * 24 + hour;
            let cell = RectF::new(grid.x + hour as f32 * (cw + gap), y, cw, ch);
            let radius = (cw.min(ch) * 0.3).min(4.0);
            if slot == now {
                d.fill("week-now", RectF::new(cell.x - 2.0, cell.y - 2.0, cell.w + 4.0, cell.h + 4.0), radius + 2.0, Color::WHITE);
            }
            match cx.week.get(slot).copied().flatten() {
                Some(v) => {
                    if v > 0.8 {
                        let id = d.id("week-glow");
                        d.out.extend(nova_paint::recipe::shadows(&id, cell, radius, &[(0.0, 8.0, 0.0, heat(1.0).with_alpha(0.5))]));
                    }
                    d.fill("week-cell", cell, radius, heat(v));
                }
                None => d.fill("week-none", cell, radius, track),
            }
        }
    }
    let y = grid.y + 7.0 * (ch + gap) + 1.0;
    for (i, label) in ["0:00", "6:00", "12:00", "18:00"].iter().enumerate() {
        d.line(grid.x + i as f32 * 6.0 * (cw + gap), y, hours_h - 2.0, *label, d.ts(10.0, 500, ink2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_runs_from_deep_blue_to_orange_and_busy_threads_turn_hot() {
        let near = |a: Color, b: Color| (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() < 1e-4;
        assert!(near(heat(0.0), Color::hex(HEAT[0])));
        assert!(near(heat(1.0), Color::hex(HEAT[3])));
        assert!(heat(0.9).r > heat(0.2).r, "warmer when busier");
        assert_eq!(core_look(0.1), (look::CPU, false));
        assert_eq!(core_look(0.9), (look::POWER, true));
    }
}
