// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The chart of a speed test in the sheet: read (and write) rate over the
//! position on the disk, access times as dots on a scale of their own,
//! light grid lines with their values, the disk's start and end, a legend.
//! The lines and dots are pixels (`ui::plot`), cached by what they show.

use super::{Col, GAP};
use crate::speed::words;
use crate::ui::plot::{Dots, Line, Plot};
use nova_anim::RectF;
use nova_app::Measure;
use nova_disks::bench::BenchResult;
use nova_paint::{PlateStyle, Prim};
use nova_theme::Color;

const H: f32 = 148.0;
const PAD: f32 = 12.0;
/// Room under the plot: the disk's ends, then the legend.
const FOOT: f32 = 36.0;

/// The smallest of 1, 2, 2.5, 5 × 10ⁿ at or above `x`.
pub(super) fn nice(x: f64) -> f64 {
    if x <= 0.0 || !x.is_finite() {
        return 1.0;
    }
    let p = 10f64.powf(x.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|k| k * p).find(|v| *v >= x * 0.999_999).unwrap_or(10.0 * p)
}

/// The plot of `r` scaled to `top` bytes per second and `atop` seconds.
pub(super) fn plot(r: &BenchResult, top: f64, atop: f64, colors: [Color; 3]) -> Plot {
    let span = r.size.saturating_sub(r.sample_size).max(1) as f64;
    let series = |s: &[nova_disks::bench::Sample]| -> Vec<(f32, f32)> { s.iter().map(|s| ((s.offset as f64 / span).min(1.0) as f32, (s.rate / top).min(1.0) as f32)).collect() };
    let mut lines = vec![Line { points: series(&r.read), color: colors[0], fill: true, width: 2.0 }];
    if !r.write.is_empty() {
        lines.push(Line { points: series(&r.write), color: colors[1], fill: false, width: 1.75 });
    }
    let size = r.size.max(1) as f64;
    let dots = r.access.iter().map(|a| ((a.offset as f64 / size) as f32, (a.secs / atop).min(1.0) as f32)).collect();
    Plot { lines, dots: vec![Dots { points: dots, color: colors[2].with_alpha(0.5), r: 1.3 }] }
}

pub(super) fn chart(c: &mut Col, r: &BenchResult, m: &mut dyn Measure) {
    let d = &mut *c.d;
    let frame = RectF::new(c.x, c.y, c.w, H);
    let bg = if d.dark { Color::WHITE.with_alpha(0.08) } else { d.gl_sh().with_alpha(0.07) };
    d.fill("chart", frame, 14.0, bg);
    let area = RectF::new(frame.x + PAD, frame.y + PAD + 4.0, frame.w - 2.0 * PAD, H - 2.0 * PAD - 4.0 - FOOT);
    let peak = r.read.iter().chain(&r.write).map(|s| s.rate).fold(0.0, f64::max);
    let top = nice(peak * 1.08);
    // Access times on a scale of their own, roomy enough that the dots keep
    // to the lower part, under the rate lines.
    let atop = nice(r.access.iter().map(|a| a.secs).fold(0.0, f64::max) * 2.5);
    let colors = [d.acc[1], d.success()[1], d.violet()];
    // Grid: the top, the middle and the floor; the top's rate over it,
    // where no line reaches.
    let line = d.p.line;
    let label = d.ts(10.5, 500, d.ink3());
    for k in [1.0f32, 0.5, 0.0] {
        let y = (area.y + area.h * (1.0 - k)).round();
        d.fill("chart-grid", RectF::new(area.x, y, area.w, 1.0), 0.0, line);
    }
    d.line(area.x, area.y - 15.0, 14.0, words::rate(top), label);
    if !r.access.is_empty() {
        let at = d.ts(10.5, 500, colors[2]);
        let t = words::access(atop);
        let tw = m.text_width(&t, &at);
        d.line(area.x + area.w - tw, area.y - 15.0, 14.0, t, at);
    }
    let bitmap = d.pixels.chart(area.w, area.h, &plot(r, top, atop, colors), d.scale);
    d.out.push(Prim::Bitmap { rect: area, bitmap, src: None });
    // The disk's start and end under the plot.
    let ends = d.ts(10.5, 500, d.ink3());
    let fy = area.y + area.h + 4.0;
    d.line(area.x, fy, 14.0, "начало диска", ends);
    let end = nova_words::size(r.size);
    let ew = m.text_width(&end, &ends);
    d.line(area.x + area.w - ew, fy, 14.0, end, ends);
    // The legend.
    let ly = fy + 16.0;
    let ls = d.ts(11.5, 500, d.ink2());
    let mut x = area.x;
    let mut items = vec![(colors[0], "Чтение")];
    if !r.write.is_empty() {
        items.push((colors[1], "Запись"));
    }
    if !r.access.is_empty() {
        items.push((colors[2], "Время доступа"));
    }
    for (color, text) in items {
        d.plate("chart-key", RectF::new(x, ly + 5.0, 8.0, 8.0), PlateStyle::fill(4.0, color, color));
        d.line(x + 13.0, ly, 18.0, text, ls);
        x += 13.0 + m.text_width(text, &ls) + 16.0;
    }
    c.y += H + GAP;
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::bench::{Access, Sample};

    #[test]
    fn nice_scales() {
        assert_eq!(nice(6.9e9 * 1.08), 1e10);
        assert_eq!(nice(1.8e9), 2e9);
        assert_eq!(nice(2.2e8), 2.5e8);
        assert_eq!(nice(4.1e-4), 5e-4);
        assert_eq!(nice(5.0), 5.0);
        assert_eq!(nice(0.0), 1.0);
    }

    #[test]
    fn points_span_the_disk() {
        let r = BenchResult {
            size: 1000,
            sample_size: 100,
            read: vec![Sample { offset: 0, rate: 5.0 }, Sample { offset: 900, rate: 10.0 }],
            write: vec![Sample { offset: 0, rate: 2.5 }],
            access: vec![Access { offset: 500, secs: 0.5 }],
            ..BenchResult::default()
        };
        let p = plot(&r, 10.0, 1.0, [Color::WHITE; 3]);
        assert_eq!(p.lines[0].points, [(0.0, 0.5), (1.0, 1.0)]);
        assert_eq!(p.lines[1].points, [(0.0, 0.25)]);
        assert_eq!(p.dots[0].points, [(0.5, 0.5)]);
    }
}
