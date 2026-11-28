// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Three fact tiles under the card (`.facts3`): the drive's health, its
//! speed and its partition table, each with a small action.

use super::header::{feel, Feel};
use super::{Act, Frame, D};
use nova_paint::wrap;
use crate::model::Shown;
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_disks::{Drive, HealthKind};
use nova_paint::button::Size;
use nova_paint::{Icon, Tint};

const GAP: f32 = 12.0;
/// The narrowest a tile gets beside the others: narrower, or too narrow
/// for a value, the tiles go one under another, each the pane's width.
const TILE_MIN: f32 = 140.0;
/// A tile's side padding.
const TILE_PAD: f32 = 16.0;

/// One tile's content: eyebrow icon and text, the value, the small print
/// and its button.
struct Fact {
    icon: Icon,
    head: &'static str,
    value: String,
    small: String,
    button: Option<(&'static str, Act)>,
}

fn health(d: &Drive) -> Fact {
    let h = d.health.as_ref();
    let (value, small, button) = match (feel(h), h) {
        (Feel::Unknown, _) | (_, None) => {
            let why = words::no_smart(d.smart);
            // Supported and on: udisks reads it when asked.
            let read = (d.smart == nova_disks::Smart::NotRead).then_some(("Считать", Act::SmartUpdate));
            (why.value.into(), why.small.into(), read)
        }
        (state, Some(h)) => {
            let mut parts = Vec::new();
            if let Some(t) = h.temperature_c {
                parts.push(format!("{} °C", t.round() as i64));
            }
            if let Some(hours) = h.power_on_hours {
                parts.push(format!("{hours} ч работы"));
            }
            if h.kind == Some(HealthKind::Ata) {
                parts.push(match h.bad_sectors.unwrap_or(0) {
                    0 => "без плохих секторов".to_string(),
                    n => format!("{n} {}", nova_words::plural(n as usize, ["плохой сектор", "плохих сектора", "плохих секторов"])),
                });
            }
            if !h.self_test.status.is_empty() {
                parts.push(format!("самотест: {}", crate::words::self_test(&h.self_test.status, h.self_test.remaining)));
            }
            let value = if state == Feel::Fine { "Исправен" } else { "Внимание" };
            (value.into(), parts.join(" · "), Some(("Подробнее", Act::Smart)))
        }
    };
    Fact { icon: Icon::Pulse, head: "Здоровье", value, small, button }
}

/// The speed tile: the last result, «Не измерена», or a run under way.
fn speed(last: Option<&nova_disks::bench::BenchResult>, running: bool, image: bool) -> Fact {
    let button = (!image).then_some((if last.is_some() { "Ещё раз" } else { "Измерить" }, Act::Bench));
    let (value, small) = match (last, running) {
        (_, true) => ("Измеряется…".to_string(), "Тест идёт в листе «Тест скорости».".to_string()),
        (Some(r), _) => crate::speed::words::tile(r, crate::speed::words::now()),
        (None, _) => ("Не измерена".into(), "Тест читает и пишет по всему диску, данные не трогает.".into()),
    };
    Fact { icon: Icon::Gauge, head: "Скорость", value, small, button }
}

fn layout(d: &Drive) -> Fact {
    let n = d.partitions().count();
    let small = if n > 0 {
        let bus = words::bus(d);
        format!("{n} {}{}", nova_words::plural(n, ["раздел", "раздела", "разделов"]), if bus.is_empty() { String::new() } else { format!(" · {bus}") })
    } else if d.volumes.is_empty() {
        "Диск можно разметить целиком".into()
    } else {
        "Файловая система на весь диск".into()
    };
    Fact { icon: Icon::Table, head: "Разметка", value: words::table(d.table.as_ref()), small, button: None }
}

/// The tiles' rects for tiles of `heights` (each at the width it gets)
/// in a pane `w` wide from (`x`, `y`): a row of three, or `stacked` one
/// under another.
fn tile_rects(heights: &[f32], x: f32, y: f32, w: f32, stacked: bool) -> Vec<RectF> {
    if stacked {
        let mut ty = y;
        return heights
            .iter()
            .map(|&h| {
                let r = RectF::new(x, ty, w, h);
                ty += h + GAP;
                r
            })
            .collect();
    }
    let n = heights.len() as f32;
    let tw = (w - (n - 1.0) * GAP) / n;
    let h = heights.iter().copied().fold(0.0, f32::max);
    (0..heights.len()).map(|i| RectF::new(x + i as f32 * (tw + GAP), y, tw, h)).collect()
}

/// The tiles from `y`; returns their bottom.
pub(super) fn facts(d: &mut D, f: &Frame, s: &Shown, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let speed = speed(f.speed.last(s.drive), f.speed.running(&s.drive.id), s.image);
    let tiles = [health(s.drive), speed, layout(s.drive)];
    let small = d.ts(12.0, 400, d.ink2());
    let vs = d.ts(17.0, 650, d.ink());
    let row_w = (w - 2.0 * GAP) / 3.0;
    let fits = |t: &Fact, m: &mut dyn Measure| {
        let button = t.button.as_ref().map_or(0.0, |(label, _)| d.button_w(label, Size::S, false, m));
        m.text_width(&t.value, &vs).max(button) <= row_w - 2.0 * TILE_PAD
    };
    let stacked = row_w < TILE_MIN || !tiles.iter().all(|t| fits(t, m));
    let tw = if stacked { w } else { row_w };
    let texts: Vec<Vec<String>> = tiles.iter().map(|t| wrap::lines(&t.small, tw - 2.0 * TILE_PAD, usize::MAX, &small, m).lines).collect();
    let content = |t: &Fact, lines: usize| 14.0 + 4.0 + 22.0 + 4.0 + lines as f32 * 17.0 + if t.button.is_some() { 4.0 + 6.0 + 28.0 } else { 0.0 };
    let heights: Vec<f32> = tiles.iter().zip(&texts).map(|(t, l)| content(t, l.len()) + 28.0).collect();
    let rects = tile_rects(&heights, x, y, w, stacked);
    let bottom = rects.iter().map(|r| r.y + r.h).fold(y, f32::max);
    for ((t, lines), r) in tiles.iter().zip(texts).zip(rects) {
        d.tile("fact", r, 18.0);
        d.hit(r, Act::Nothing);
        let (ix, mut cy) = (r.x + TILE_PAD, r.y + 14.0);
        let iw = r.w - 2.0 * TILE_PAD;
        let c = d.ink2();
        d.icon(RectF::new(ix, cy + 0.5, 13.0, 13.0), t.icon, c);
        let eb = d.mono(10.5, 500, c, 0.12);
        d.line(ix + 21.0, cy, 14.0, m.ellipsize(&t.head.to_uppercase(), iw - 21.0, &eb), eb);
        cy += 14.0 + 4.0;
        d.line(ix, cy, 22.0, m.ellipsize(&t.value, iw, &vs), vs);
        cy += 22.0 + 4.0;
        for l in lines {
            d.line(ix, cy, 17.0, l, small);
            cy += 17.0;
        }
        if let Some((label, act)) = &t.button {
            cy += 4.0 + 6.0;
            d.button(ix, cy, label, Size::S, None, Tint::Clear, act.clone(), m);
        }
    }
    bottom
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;

    #[test]
    fn tiles_go_one_under_another_when_a_row_has_no_room() {
        let row = tile_rects(&[150.0, 170.0, 120.0], 10.0, 100.0, 600.0, false);
        assert!(row.iter().all(|r| r.y == 100.0 && r.h == 170.0), "one row, the tallest's height: {row:?}");
        assert!((row[2].x + row[2].w - 610.0).abs() < 0.01 && (row[1].x - (row[0].x + row[0].w) - GAP).abs() < 0.01);
        let col = tile_rects(&[150.0, 170.0, 120.0], 10.0, 100.0, 300.0, true);
        assert!(col.iter().all(|r| r.x == 10.0 && r.w == 300.0), "{col:?}");
        assert_eq!(col.iter().map(|r| (r.y, r.h)).collect::<Vec<_>>(), [(100.0, 150.0), (262.0, 170.0), (444.0, 120.0)]);
        for p in col.windows(2) {
            assert!(p[1].y >= p[0].y + p[0].h, "none on another: {col:?}");
        }
    }

    #[test]
    fn tiles_say_what_the_drive_reports() {
        let s = server();
        let nvme = health(&s.drives[0]);
        assert_eq!(nvme.value, "Исправен");
        assert!(nvme.small.starts_with("29 °C · 41 ч работы"), "{}", nvme.small);
        // The Seagate's SMART is there but not read: «Считать» reads it.
        let sea = health(&s.drives[1]);
        assert_eq!((sea.value.as_str(), sea.button.map(|b| b.1)), ("Не считан", Some(Act::SmartUpdate)));
        let mut read = s.drives[1].clone();
        read.smart = nova_disks::Smart::Read;
        read.health = Some(nova_disks::Health { kind: Some(HealthKind::Ata), bad_sectors: Some(0), ..Default::default() });
        assert!(health(&read).small.contains("без плохих секторов"));
        // The Kingston SATA: udisks says unsupported; the disk is not to blame.
        let mac = health(&s.drives[2]);
        assert_eq!(mac.value, "Не виден");
        assert!(mac.small.contains("udev") && mac.button.is_none(), "{}", mac.small);
        assert_eq!(layout(&s.drives[0]).small, "3 раздела · NVMe");
        assert_eq!((layout(&s.drives[3]).value.as_str(), layout(&s.drives[3]).small.as_str()), ("Нет", "Диск можно разметить целиком"));
    }

    #[test]
    fn the_speed_tile_keeps_the_last_result() {
        use nova_disks::bench::{Access, BenchResult, Sample};
        assert_eq!(speed(None, false, false).value, "Не измерена");
        assert!(speed(None, false, true).button.is_none(), "images are not measured");
        let r = BenchResult {
            when: crate::speed::words::now(),
            read: vec![Sample { offset: 0, rate: 6.9e9 }],
            write: vec![Sample { offset: 0, rate: 6.4e9 }],
            access: vec![Access { offset: 0, secs: 8e-5 }],
            ..BenchResult::default()
        };
        let t = speed(Some(&r), false, false);
        assert_eq!(t.value, "6,9 ГБ/с");
        assert!(t.small.starts_with("запись 6,4 ГБ/с · доступ 0,08 мс · "), "{}", t.small);
        assert_eq!(t.button.map(|b| b.0), Some("Ещё раз"));
        assert_eq!(speed(Some(&r), true, false).value, "Измеряется…");
    }
}
