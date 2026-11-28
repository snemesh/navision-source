// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who is at work: «Агенты» — each agent an orb that breathes while it
//! works, its project and how long it has run — and «Кто занял память»,
//! the memory in use cut into tiles by program (a treemap), what is free
//! a bar under it.

use super::model::{self, Block};
use super::{head, missing, Ctx};
use crate::ui::D;
use nova_anim::RectF;
use nova_app::Measure;
use nova_monitor::Snapshot;
use nova_paint::PlateStyle;
use nova_theme::Color;

/// An agent's row, logical px, and the room between rows.
const ROW: f32 = 64.0;
const ROW_GAP: f32 = 8.0;
/// How fast a working agent's orb breathes, breaths a second.
const BREATH: f32 = 0.45;
/// Cores an agent's bar is full at: a CLI and the build it runs.
const FULL_CORES: f32 = 4.0;

pub fn agents(d: &mut D, r: RectF, body: RectF, s: &Snapshot, cx: &Ctx, m: &mut dyn Measure) {
    let all = model::agents(s);
    let busy = all.iter().filter(|a| a.busy).count();
    let corner = if all.is_empty() { String::new() } else { format!("работают: {busy}") };
    head(d, r, "Агенты", &corner, None, m);
    if all.is_empty() {
        missing(d, body, "Агентов сейчас нет. Здесь появятся Claude Code, Codex и другие, когда их запустят.", m);
        return;
    }
    let fit = (((body.h + ROW_GAP) / (ROW + ROW_GAP)).floor() as usize).max(1);
    let row_h = if body.h < 2.0 * ROW + ROW_GAP { (body.h - ROW_GAP) / 2.0 } else { ROW };
    let cores = s.threads.len().max(1) as f32;
    let (ink, ink2, track) = (d.ink(), d.ink2(), d.track());
    for (j, a) in all.iter().take(fit).enumerate() {
        let row = RectF::new(body.x, body.y + j as f32 * (row_h + ROW_GAP), body.w, row_h);
        d.fill("agent-row", row, 16.0, track);
        let orb = (row_h - 22.0).clamp(22.0, 38.0);
        let o = RectF::new(row.x + 12.0, row.y + (row_h - orb) / 2.0, orb, orb);
        if a.busy {
            // A ring that swells and fades, again and again.
            let t = (cx.phase * BREATH + j as f32 * 0.3).fract();
            let grow = orb * 0.35 * t;
            let halo = RectF::new(o.x - grow / 2.0, o.y - grow / 2.0, o.w + grow, o.h + grow);
            d.fill("agent-halo", halo, halo.w / 2.0, a.colors[1].with_alpha(0.55 * (1.0 - t)));
        }
        let id = d.id("agent-glow");
        let glow = if a.busy { a.colors[1].with_alpha(0.8) } else { a.colors[1].with_alpha(0.25) };
        d.out.extend(nova_paint::recipe::shadows(&id, o, orb / 2.0, &[(0.0, 16.0, 0.0, glow)]));
        let (light, deep) = if a.busy { (a.colors[0], a.colors[1]) } else { (Color::hex(0xEEF0F8), Color::hex(0x8C93A6)) };
        d.plate("agent-orb", o, PlateStyle { rim: Color::WHITE.with_alpha(0.5), ..PlateStyle::fill(orb / 2.0, light, deep) });
        let x = o.x + orb + 12.0;
        let state = if a.busy { crate::words::span(a.age) } else { "ждёт".to_string() };
        let sw = d.line_right(row.x + row.w - 12.0, row.y, row_h, &state, d.mono(11.5, 500, ink2), m);
        let w = row.x + row.w - 12.0 - sw - 12.0 - x;
        let compact = row_h < 56.0;
        let name_y = if compact { row.y + (row_h - 34.0) / 2.0 } else { row.y + 9.0 };
        d.line_cut(x, name_y, 18.0, &a.name, w, d.ts(13.0, 650, ink), m);
        let project = if a.project.is_empty() { "без папки".to_string() } else { a.project.clone() };
        d.line_cut(x, name_y + 17.0, 16.0, &project, w, d.ts(11.5, 450, ink2), m);
        if !compact {
            let share = if a.busy { (a.cpu * cores / FULL_CORES).clamp(0.04, 1.0) } else { 0.0 };
            d.bar(RectF::new(x, row.y + row_h - 14.0, w, 4.0), share, a.colors);
        }
    }
}

/// A tile shows its name when at least this big, and its size under it
/// when this much taller, logical px.
const NAME_W: f32 = 52.0;
const NAME_H: f32 = 26.0;
const SIZE_H: f32 = 42.0;

pub fn memmap(d: &mut D, r: RectF, body: RectF, s: &Snapshot, m: &mut dyn Measure) {
    let mem = &s.memory;
    head(d, r, "Кто занял память", &format!("{} из {}", nova_words::memory(mem.used), nova_words::memory(mem.total)), None, m);
    let blocks = model::memmap(s);
    if blocks.is_empty() || mem.total == 0 {
        missing(d, body, "читаю процессы…", m);
        return;
    }
    let bar_h = 22.0;
    let area = RectF::new(body.x - 2.0, body.y, body.w + 4.0, body.h - bar_h);
    let ink2 = d.ink2();
    for (b, t) in blocks.iter().zip(split(&blocks, area)) {
        let tile = RectF::new(t.x + 2.0, t.y + 2.0, (t.w - 4.0).max(1.0), (t.h - 4.0).max(1.0));
        d.plate("mem-tile", tile, PlateStyle { rim: Color::WHITE.with_alpha(0.25), ..PlateStyle::fill(10.0_f32.min(tile.w / 2.0), b.colors[0], b.colors[1]) });
        if tile.w >= NAME_W && tile.h >= NAME_H {
            let size = nova_words::memory(b.bytes);
            let ss = d.ts(10.5, 500, Color::WHITE.with_alpha(0.85));
            if tile.h >= SIZE_H {
                d.line_cut(tile.x + 8.0, tile.y + 5.0, 16.0, &b.name, tile.w - 14.0, d.ts(11.5, 650, Color::WHITE), m);
                d.line_cut(tile.x + 8.0, tile.y + 21.0, 15.0, &size, tile.w - 14.0, ss, m);
            } else {
                // Too low for two lines: the size at the right of the name's line, if both fit.
                let sw = m.text_width(&size, &ss);
                let room = tile.w - 14.0 - sw - 6.0;
                let with_size = room >= NAME_W - 14.0;
                if with_size {
                    d.line_right(tile.x + tile.w - 6.0, tile.y + 5.0, 16.0, &size, ss, m);
                }
                let w = if with_size { room } else { tile.w - 14.0 };
                d.line_cut(tile.x + 8.0, tile.y + 5.0, 16.0, &b.name, w, d.ts(11.5, 650, Color::WHITE), m);
            }
        }
    }
    let y = body.y + body.h - bar_h + 10.0;
    let free = format!("свободно {}", nova_words::memory(mem.total.saturating_sub(mem.used)));
    let fw = d.line_right(body.x + body.w, y - 5.0, 16.0, &free, d.ts(11.0, 500, ink2), m);
    d.bar(RectF::new(body.x, y + 1.0, body.w - fw - 10.0, 6.0), mem.used as f32 / mem.total as f32, crate::ui::look::MEMORY);
}

/// The tiles of `blocks` (the biggest first) over `r`: halves of the
/// total in turn, cut across the longer side, so each tile keeps a shape
/// near a square.
pub fn split(blocks: &[Block], r: RectF) -> Vec<RectF> {
    let mut out = Vec::with_capacity(blocks.len());
    lay(&blocks.iter().map(|b| b.bytes as f64).collect::<Vec<_>>(), r, &mut out);
    out
}

fn lay(sizes: &[f64], r: RectF, out: &mut Vec<RectF>) {
    match sizes.len() {
        0 => {}
        1 => out.push(r),
        n => {
            let total: f64 = sizes.iter().sum::<f64>().max(1.0);
            let (mut acc, mut cut) = (0.0, 1);
            for (i, s) in sizes[..n - 1].iter().enumerate() {
                acc += s;
                cut = i + 1;
                if acc >= total / 2.0 {
                    break;
                }
            }
            let f = (sizes[..cut].iter().sum::<f64>() / total) as f32;
            let (a, b) = if r.w >= r.h * 1.4 {
                (RectF { w: r.w * f, ..r }, RectF { x: r.x + r.w * f, w: r.w * (1.0 - f), ..r })
            } else {
                (RectF { h: r.h * f, ..r }, RectF { y: r.y + r.h * f, h: r.h * (1.0 - f), ..r })
            };
            lay(&sizes[..cut], a, out);
            lay(&sizes[cut..], b, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(bytes: u64) -> Block {
        Block { name: String::new(), bytes, colors: crate::ui::look::CPU }
    }

    #[test]
    fn tiles_cover_the_area_by_size_without_overlapping() {
        let blocks: Vec<Block> = [9, 6, 4, 3, 2].map(block).into();
        let r = RectF::new(0.0, 0.0, 348.0, 100.0);
        let tiles = split(&blocks, r);
        assert_eq!(tiles.len(), 5);
        let area: f32 = tiles.iter().map(|t| t.w * t.h).sum();
        assert!((area - r.w * r.h).abs() < 1.0, "the whole area");
        for (t, b) in tiles.iter().zip(&blocks) {
            let share = t.w * t.h / (r.w * r.h);
            assert!((share - b.bytes as f32 / 24.0).abs() < 0.01, "by size: {share}");
        }
        for (i, a) in tiles.iter().enumerate() {
            for b in &tiles[i + 1..] {
                let apart = a.x + a.w <= b.x + 0.01 || b.x + b.w <= a.x + 0.01 || a.y + a.h <= b.y + 0.01 || b.y + b.h <= a.y + 0.01;
                assert!(apart, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn with_small_programs_merged_every_tile_of_a_middle_widget_is_big_enough_to_name() {
        // What «Прочее» leaves: no program under 1.5 GB of 64, 20 GB in use.
        let gb = 1u64 << 30;
        let blocks: Vec<Block> = [9 * gb, 6 * gb, 3 * gb, 2 * gb].map(block).into();
        for t in split(&blocks, RectF::new(0.0, 0.0, 348.0, 100.0)) {
            assert!(t.w - 4.0 >= NAME_W && t.h - 4.0 >= NAME_H, "{t:?}");
        }
    }
}
