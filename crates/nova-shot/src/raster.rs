// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Marks onto pixels (tiny-skia for shapes, cosmic-text for text): one
//! implementation for the window and the saved PNG.

use crate::{
    arrow::{outline, Curve, Head, Outline},
    callout,
    caret::Stops,
    geom::{Pt, RectF},
    image::{average, Image},
    mark::{Mark, Rgba, Shape},
};
use nova_edit::grapheme::{self, Glyph};
use cosmic_text::{Attrs, Buffer, Color as CtColor, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

/// Where the picture's pixels land on the pixmap: `p × k + (dx, dy)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Xf {
    pub k: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Xf {
    pub fn p(&self, p: Pt) -> Pt {
        (p.0 * self.k + self.dx, p.1 * self.k + self.dy)
    }

    pub fn r(&self, r: RectF) -> RectF {
        RectF::new(r.x * self.k + self.dx, r.y * self.k + self.dy, r.w * self.k, r.h * self.k)
    }
}

/// Weight of text marks; steps are bolder.
const TEXT_WEIGHT: u16 = 600;
const STEP_WEIGHT: u16 = 700;
/// The halo under strokes: dark, a little below, like a soft shadow.
const HALO: Rgba = Rgba([0, 0, 0, 64]);
const INK: Rgba = Rgba([0x1C, 0x1C, 0x1E, 255]);

/// The system's fonts, loaded once when the first text is measured or
/// drawn (loading them takes a moment).
pub struct Fonts {
    system: FontSystem,
    swash: SwashCache,
    family: String,
}

impl Fonts {
    /// Text in `family` (the theme's UI font).
    pub fn new(family: &str) -> Self {
        Self { system: FontSystem::new(), swash: SwashCache::new(), family: family.to_owned() }
    }

    fn layout(&mut self, text: &str, px: f32, weight: u16) -> Buffer {
        let mut buf = Buffer::new(&mut self.system, Metrics::new(px.max(1.0), (px * 1.25).max(1.0)));
        buf.set_size(None, None);
        let attrs = Attrs::new().family(Family::Name(&self.family)).weight(Weight(weight));
        buf.set_text(text, &attrs, Shaping::Advanced, None);
        buf.shape_until_scroll(&mut self.system, false);
        buf
    }

    /// What `text` takes at `px`: (width, height), every line counted.
    pub fn measure(&mut self, text: &str, px: f32, weight: u16) -> (f32, f32) {
        let buf = self.layout(text, px, weight);
        let mut w: f32 = 0.0;
        let mut h: f32 = 0.0;
        for run in buf.layout_runs() {
            w = w.max(run.line_w);
            h = h.max(run.line_top + run.line_height);
        }
        (w.ceil(), h.ceil().max(px * 1.25))
    }

    /// The size of a text mark's text, in the picture's pixels.
    pub fn text_size(&mut self, text: &str, px: f32) -> (f32, f32) {
        self.measure(text, px, TEXT_WEIGHT)
    }

    /// Where a caret can stand in a text mark's `text` at `px`: each
    /// line's places between letters (grapheme clusters), as drawn.
    pub fn stops(&mut self, text: &str, px: f32) -> Stops {
        let buf = self.layout(text, px, TEXT_WEIGHT);
        let lines: Vec<&str> = text.split('\n').collect();
        let mut glyphs: Vec<Vec<Glyph>> = vec![Vec::new(); lines.len()];
        let mut widths = vec![0.0f32; lines.len()];
        for run in buf.layout_runs() {
            let (Some(line), Some(w)) = (glyphs.get_mut(run.line_i), widths.get_mut(run.line_i)) else { continue };
            *w = w.max(run.line_w);
            line.extend(run.glyphs.iter().map(|g| Glyph { start: g.start, end: g.end, x: g.x, w: g.w, rtl: g.level.is_rtl() }));
        }
        let mut start = 0;
        let stops = lines
            .iter()
            .zip(glyphs.iter().zip(widths))
            .map(|(line, (glyphs, w))| {
                let out = grapheme::stops(line, glyphs, w).into_iter().map(|(i, x)| (start + i, x)).collect();
                start += line.len() + 1;
                out
            })
            .collect();
        Stops(stops)
    }

    /// `text` with its top left at `at` (pixmap px), with a halo of
    /// `halo` around the letters when given.
    #[allow(clippy::too_many_arguments)] // a text run: the pixmap, the text, where, size, weight, colour and halo
    fn draw(&mut self, pm: &mut Pixmap, text: &str, at: Pt, px: f32, weight: u16, color: Rgba, halo: Option<Rgba>) {
        let mut buf = self.layout(text, px, weight);
        let (tw, th) = {
            let mut w: f32 = 0.0;
            let mut h: f32 = 0.0;
            for run in buf.layout_runs() {
                w = w.max(run.line_w);
                h = h.max(run.line_top + run.line_height);
            }
            (w.ceil() as i32 + 4, h.ceil() as i32 + 4)
        };
        // Coverage of the letters, then the halo grown from it.
        let pad = if halo.is_some() { (px * 0.09).ceil().max(1.0) as i32 } else { 0 };
        let (mw, mh) = (tw + 2 * pad, th + 2 * pad);
        let mut mask = vec![0u8; (mw * mh) as usize];
        buf.draw(&mut self.system, &mut self.swash, CtColor::rgba(255, 255, 255, 255), |x, y, w, h, c| {
            for yy in y..y + h as i32 {
                for xx in x..x + w as i32 {
                    let (mx, my) = (xx + pad, yy + pad);
                    if mx >= 0 && my >= 0 && mx < mw && my < mh {
                        let i = (my * mw + mx) as usize;
                        mask[i] = mask[i].max(c.a());
                    }
                }
            }
        });
        let origin = (at.0.round() as i32 - pad, at.1.round() as i32 - pad);
        if let Some(halo) = halo {
            let grown = dilate(&mask, mw, mh, pad);
            blend_mask(pm, &grown, mw, mh, origin, halo);
        }
        blend_mask(pm, &mask, mw, mh, origin, color);
    }
}

/// Each pixel the largest coverage within `r` of it: a halo around letters.
fn dilate(mask: &[u8], w: i32, h: i32, r: i32) -> Vec<u8> {
    let mut out = vec![0u8; mask.len()];
    let r2 = r * r;
    for y in 0..h {
        for x in 0..w {
            let mut m = 0u8;
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy > r2 {
                        continue;
                    }
                    let (sx, sy) = (x + dx, y + dy);
                    if sx >= 0 && sy >= 0 && sx < w && sy < h {
                        m = m.max(mask[(sy * w + sx) as usize]);
                    }
                }
            }
            out[(y * w + x) as usize] = m;
        }
    }
    out
}

/// `color` over the pixmap through a coverage mask placed at `origin`.
fn blend_mask(pm: &mut Pixmap, mask: &[u8], mw: i32, mh: i32, origin: (i32, i32), color: Rgba) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    let [r, g, b, a] = color.0.map(|c| c as f32 / 255.0);
    for my in 0..mh {
        let y = origin.1 + my;
        if y < 0 || y >= ph {
            continue;
        }
        for mx in 0..mw {
            let x = origin.0 + mx;
            let cov = mask[(my * mw + mx) as usize];
            if x < 0 || x >= pw || cov == 0 {
                continue;
            }
            let sa = a * cov as f32 / 255.0;
            let i = ((y * pw + x) * 4) as usize;
            let src = [r * sa, g * sa, b * sa, sa];
            for k in 0..4 {
                let d = data[i + k] as f32 / 255.0;
                data[i + k] = ((src[k] + d * (1.0 - sa)) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(c.0[0], c.0[1], c.0[2], c.0[3]));
    p.anti_alias = true;
    p
}

fn stroke(width: f32) -> Stroke {
    Stroke { width: width.max(0.5), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }
}

/// Draw `mark` onto `pm`; `u` is the document's unit, `xf` maps the
/// picture's pixels onto the pixmap, `base` is the picture (blur).
pub fn draw_mark(pm: &mut Pixmap, mark: &Mark, u: f32, xf: Xf, base: &Image, fonts: &mut Fonts) {
    let k = xf.k;
    let w = mark.width.stroke(u) * k;
    // The halo: a wider dark stroke, a little lower.
    let halo_w = w + 2.4 * u * k;
    let drop = Transform::from_translate(0.0, 0.8 * u * k);
    let color = mark.color;
    match &mark.shape {
        Shape::Arrow { .. } => draw_arrow(pm, mark, u, xf),
        Shape::AiArrow { from, to, n } => {
            let (a, b) = (xf.p(*from), xf.p(*to));
            let Some(o) = outline(&[a, b], Head::Filled, w) else { return };
            // A white halo: the AI arrow reads on dark and light alike.
            draw_outline(pm, &o, Rgba([255, 255, 255, 170]), 2.4 * u * k, Transform::identity());
            draw_outline(pm, &o, color, 0.0, Transform::identity());
            // Its number on a disc at the tail, out of the way of what it points at.
            let r = mark.width.step(u) * 0.8 * k;
            let Some(disc) = PathBuilder::from_circle(a.0, a.1, r) else { return };
            pm.fill_path(&disc, &paint(HALO), FillRule::Winding, drop, None);
            pm.fill_path(&disc, &paint(color), FillRule::Winding, Transform::identity(), None);
            pm.stroke_path(&disc, &paint(Rgba::WHITE), &stroke(1.4 * u * k), Transform::identity(), None);
            let label = n.to_string();
            let px = r * if label.len() > 1 { 0.95 } else { 1.15 };
            let (tw, th) = fonts.measure(&label, px, STEP_WEIGHT);
            fonts.draw(pm, &label, (a.0 - tw / 2.0, a.1 - th / 2.0), px, STEP_WEIGHT, Rgba::WHITE, None);
        }
        Shape::Line { from, to } => {
            let mut pb = PathBuilder::new();
            let (a, b) = (xf.p(*from), xf.p(*to));
            pb.move_to(a.0, a.1);
            pb.line_to(b.0, b.1);
            let Some(path) = pb.finish() else { return };
            pm.stroke_path(&path, &paint(HALO), &stroke(halo_w), drop, None);
            pm.stroke_path(&path, &paint(color), &stroke(w), Transform::identity(), None);
        }
        Shape::Oval(r) | Shape::Box(r) => {
            let r = xf.r(*r);
            let Some(rect) = Rect::from_xywh(r.x, r.y, r.w.max(0.5), r.h.max(0.5)) else { return };
            let path = match mark.shape {
                Shape::Oval(_) => PathBuilder::from_oval(rect),
                _ => Some(PathBuilder::from_rect(rect)),
            };
            let Some(path) = path else { return };
            pm.stroke_path(&path, &paint(HALO), &stroke(halo_w), drop, None);
            pm.stroke_path(&path, &paint(color), &stroke(w), Transform::identity(), None);
        }
        Shape::Marker(points) => {
            let mut pb = PathBuilder::new();
            let first = xf.p(points[0]);
            pb.move_to(first.0, first.1);
            if points.len() == 1 {
                pb.line_to(first.0 + 0.01, first.1);
            }
            for p in &points[1..] {
                let p = xf.p(*p);
                pb.line_to(p.0, p.1);
            }
            let Some(path) = pb.finish() else { return };
            let ink = Rgba([color.0[0], color.0[1], color.0[2], 100]);
            pm.stroke_path(&path, &paint(ink), &stroke(mark.width.marker(u) * k), Transform::identity(), None);
        }
        Shape::Text { at, text, .. } => {
            let px = mark.width.text(u) * k;
            let Some((plate, tip)) = mark.plate(u) else {
                if text.is_empty() {
                    return;
                }
                let halo = if color.is_light() { Rgba([0, 0, 0, 150]) } else { Rgba([255, 255, 255, 200]) };
                return fonts.draw(pm, text, xf.p(*at), px, TEXT_WEIGHT, color, Some(halo));
            };
            // The plate (and the tail) in the mark's colour with a soft drop,
            // the letters on it in white or ink, whichever reads.
            let plate = xf.r(plate);
            if let Some(path) = callout::outline(plate, callout::radius(plate, px), tip.map(|t| xf.p(t))) {
                pm.stroke_path(&path, &paint(HALO), &stroke(1.6 * u * k), drop, None);
                pm.fill_path(&path, &paint(HALO), FillRule::Winding, drop, None);
                pm.fill_path(&path, &paint(color), FillRule::Winding, Transform::identity(), None);
            }
            if !text.is_empty() {
                let fg = if color.is_light() { INK } else { Rgba::WHITE };
                fonts.draw(pm, text, xf.p(*at), px, TEXT_WEIGHT, fg, None);
            }
        }
        Shape::Step { at, n } => {
            let c = xf.p(*at);
            let r = mark.width.step(u) * k;
            let ring = 1.6 * u * k;
            let Some(disc) = PathBuilder::from_circle(c.0, c.1, r) else { return };
            pm.fill_path(&disc, &paint(HALO), FillRule::Winding, drop, None);
            pm.fill_path(&disc, &paint(color), FillRule::Winding, Transform::identity(), None);
            let edge = if color == Rgba::WHITE { Rgba([0, 0, 0, 70]) } else { Rgba::WHITE };
            pm.stroke_path(&disc, &paint(edge), &stroke(ring), Transform::identity(), None);
            let label = n.to_string();
            let px = r * if label.len() > 1 { 0.95 } else { 1.15 };
            let (tw, th) = fonts.measure(&label, px, STEP_WEIGHT);
            let fg = if color.is_light() { INK } else { Rgba::WHITE };
            fonts.draw(pm, &label, (c.0 - tw / 2.0, c.1 - th / 2.0), px, STEP_WEIGHT, fg, None);
        }
        Shape::Blur(r) => blur(pm, *r, mark.width.block(u), xf, base),
        // Drawn together, under the marks: [`spotlight`].
        Shape::Spot(_) => {}
    }
}

/// A dim layer `w`×`h` with `holes` cut in it (pixmap px, corners rounded
/// by `radius`): what the spotlight lays over the picture.
pub fn spotlight(w: u32, h: u32, holes: &[RectF], radius: f32) -> Option<tiny_skia::Pixmap> {
    let mut pm = tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
    pm.fill(tiny_skia::Color::from_rgba8(0, 0, 0, SPOT_DIM));
    let mut clear = tiny_skia::Paint { blend_mode: tiny_skia::BlendMode::Clear, anti_alias: true, ..Default::default() };
    clear.set_color_rgba8(0, 0, 0, 255);
    for hole in holes {
        let mut pb = PathBuilder::new();
        callout::rounded(&mut pb, *hole, radius);
        if let Some(path) = pb.finish() {
            pm.fill_path(&path, &clear, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
        }
    }
    Some(pm)
}

/// How dark the spotlight makes what is outside it (alpha of black).
pub const SPOT_DIM: u8 = 138;


/// An arrow mark onto `pm` (nothing else: no fonts needed), with its halo.
pub fn draw_arrow(pm: &mut Pixmap, mark: &Mark, u: f32, xf: Xf) {
    let Shape::Arrow { from, to, head, bend } = &mark.shape else { return };
    let k = xf.k;
    let points: Vec<Pt> = Curve::new(*from, *to, *bend).points().into_iter().map(|p| xf.p(p)).collect();
    let Some(o) = outline(&points, *head, mark.width.stroke(u) * k) else { return };
    draw_outline(pm, &o, HALO, 2.4 * u * k, Transform::from_translate(0.0, 0.8 * u * k));
    draw_outline(pm, &o, mark.color, 0.0, Transform::identity());
}

/// An arrow's outline in `color`, every part `grow` px wider each way
/// (its halo), moved by `at`. A thin round stroke softens filled corners.
fn draw_outline(pm: &mut Pixmap, o: &Outline, color: Rgba, grow: f32, at: Transform) {
    let ink = paint(color);
    for (path, width) in &o.strokes {
        pm.stroke_path(path, &ink, &stroke(width + grow), at, None);
    }
    for path in &o.fills {
        let soft = o.strokes.first().map_or(1.0, |(_, w)| w * 0.5);
        pm.stroke_path(path, &ink, &stroke(soft + grow), at, None);
        pm.fill_path(path, &ink, FillRule::Winding, at, None);
    }
}

/// What is under `r` (picture px) as blocks of `block` px, each its
/// average colour: unreadable, and still the same picture. `r` grows to
/// whole pixels first: a pixel it cuts would keep part of its own colour.
fn blur(pm: &mut Pixmap, r: RectF, block: f32, xf: Xf, base: &Image) {
    let (x0, y0) = (r.x.floor(), r.y.floor());
    let r = RectF::new(x0, y0, (r.x + r.w).ceil() - x0, (r.y + r.h).ceil() - y0);
    let Some(r) = crate::geom::intersect(r, base.rect()) else { return };
    let block = block.max(2.0);
    let mut y = (r.y / block).floor() * block;
    while y < r.y + r.h {
        let mut x = (r.x / block).floor() * block;
        while x < r.x + r.w {
            let cell = crate::geom::intersect(RectF::new(x, y, block, block), r);
            if let Some(cell) = cell {
                let c = average(base, RectF::new(x, y, block, block));
                let d = xf.r(cell);
                if let Some(rect) = Rect::from_xywh(d.x, d.y, d.w.max(0.5), d.h.max(0.5)) {
                    let mut p = Paint::default();
                    p.set_color_rgba8(c[0], c[1], c[2], 255);
                    pm.fill_rect(rect, &p, Transform::identity(), None);
                }
            }
            x += block;
        }
        y += block;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        callout::TextFrame,
        mark::{Width, PALETTE},
    };

    fn plain(w: u32, h: u32) -> Image {
        Image { width: w, height: h, rgba: [255u8, 255, 255, 255].repeat((w * h) as usize) }
    }

    fn mark(shape: Shape) -> Mark {
        Mark { id: 1, rev: 0, shape, color: PALETTE[0].1, width: Width::Medium }
    }

    fn at(pm: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * pm.width() + x) * 4) as usize;
        let d = pm.data();
        [d[i], d[i + 1], d[i + 2], d[i + 3]]
    }

    #[test]
    fn an_arrow_is_drawn_where_it_points_and_scales_with_the_view() {
        let base = plain(200, 100);
        let mut fonts = Fonts::new("Inter");
        let a = mark(Shape::arrow((20.0, 50.0), (180.0, 50.0)));
        let mut pm = Pixmap::new(200, 100).unwrap();
        draw_mark(&mut pm, &a, 1.0, Xf { k: 1.0, dx: 0.0, dy: 0.0 }, &base, &mut fonts);
        assert_eq!(at(&pm, 100, 50), [0xFF, 0x3B, 0x30, 255], "red on the shaft");
        assert_eq!(at(&pm, 100, 10)[3], 0, "nothing far from it");
        // Half the size: the shaft at half the place.
        let mut small = Pixmap::new(100, 50).unwrap();
        draw_mark(&mut small, &a, 1.0, Xf { k: 0.5, dx: 0.0, dy: 0.0 }, &base, &mut fonts);
        assert!(at(&small, 50, 25)[3] > 200);
    }

    #[test]
    fn every_arrow_style_draws_its_head_where_it_points() {
        let base = plain(200, 120);
        let mut fonts = Fonts::new("Inter");
        let xf = Xf { k: 1.0, dx: 0.0, dy: 0.0 };
        for head in Head::ALL {
            let a = mark(Shape::Arrow { from: (20.0, 60.0), to: (180.0, 60.0), head, bend: 0.0 });
            let mut pm = Pixmap::new(200, 120).unwrap();
            draw_mark(&mut pm, &a, 1.0, xf, &base, &mut fonts);
            assert_eq!(at(&pm, 177, 60)[3], 255, "{head:?}: the tip");
            assert!(at(&pm, 100, 60)[3] > 200, "{head:?}: the shaft");
            // The head is wider than the shaft, a double one at both ends.
            let wide = at(&pm, 172, 64)[3] > 200;
            assert!(wide, "{head:?}: a head");
            assert_eq!(at(&pm, 30, 65)[3] > 200, head == Head::Double, "{head:?}: a head at the tail");
        }
        // A curved arrow passes its middle, off the straight line.
        let c = mark(Shape::Arrow { from: (20.0, 80.0), to: (180.0, 80.0), head: Head::Filled, bend: 0.2 });
        let mut pm = Pixmap::new(200, 120).unwrap();
        draw_mark(&mut pm, &c, 1.0, xf, &base, &mut fonts);
        assert!(at(&pm, 100, 48)[3] > 200 && at(&pm, 100, 80)[3] < 100);
    }

    #[test]
    fn the_spotlight_dims_all_but_its_holes() {
        let pm = spotlight(100, 60, &[RectF::new(10.0, 10.0, 30.0, 20.0), RectF::new(60.0, 30.0, 30.0, 20.0)], 4.0).unwrap();
        let a = |x: u32, y: u32| pm.pixel(x, y).unwrap().alpha();
        assert_eq!(a(2, 2), SPOT_DIM);
        assert_eq!(a(25, 20), 0, "the first hole");
        assert_eq!(a(75, 40), 0, "the second: holes never dim each other");
        assert_eq!(a(50, 20), SPOT_DIM);
    }

    #[test]
    fn text_on_a_plate_and_a_callout_fill_their_colour_with_white_letters() {
        let base = plain(240, 160);
        let mut fonts = Fonts::new("Inter");
        let (w, h) = fonts.text_size("Тут", Width::Medium.text(1.0));
        for frame in [TextFrame::Plate, TextFrame::Callout] {
            let t = mark(Shape::Text { at: (60.0, 30.0), text: "Тут".into(), size: (w, h), frame, tip: Some((30.0, 140.0)) });
            let mut pm = Pixmap::new(240, 160).unwrap();
            draw_mark(&mut pm, &t, 1.0, Xf { k: 1.0, dx: 0.0, dy: 0.0 }, &base, &mut fonts);
            assert_eq!(at(&pm, 58, 32), [0xFF, 0x3B, 0x30, 255], "{frame:?}: the plate past the letters");
            assert!(pm.data().as_chunks::<4>().0.contains(&[255, 255, 255, 255]), "{frame:?}: white letters");
            assert_eq!(at(&pm, 34, 132)[3] > 200, frame == TextFrame::Callout, "{frame:?}: a tail near the tip");
        }
        // Every way the tail points, where it meets the plate the plate stays whole.
        for tip in [(30.0, 140.0), (230.0, 140.0), (230.0, 2.0), (2.0, 2.0)] {
            let t = mark(Shape::Text { at: (90.0, 60.0), text: String::new(), size: (w, h), frame: TextFrame::Callout, tip: Some(tip) });
            let mut pm = Pixmap::new(240, 160).unwrap();
            draw_mark(&mut pm, &t, 1.0, Xf { k: 1.0, dx: 0.0, dy: 0.0 }, &base, &mut fonts);
            let (cx, cy) = ((90.0 + w / 2.0) as u32, (60.0 + h / 2.0) as u32);
            assert_eq!(at(&pm, cx, cy), [0xFF, 0x3B, 0x30, 255], "tail to {tip:?}: no hole in the plate");
        }
    }

    #[test]
    fn a_blur_is_blocks_of_the_average_colour() {
        // Left half black, right half white.
        let mut base = plain(40, 20);
        for y in 0..20 {
            for x in 0..20 {
                let i = ((y * 40 + x) * 4) as usize;
                base.rgba[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let b = Mark { width: Width::Thin, ..mark(Shape::Blur(RectF::new(0.0, 0.0, 40.0, 20.0))) };
        let mut pm = Pixmap::new(40, 20).unwrap();
        let block = Width::Thin.block(1.0);
        draw_mark(&mut pm, &b, 1.0, Xf { k: 1.0, dx: 0.0, dy: 0.0 }, &base, &mut Fonts::new("Inter"));
        assert_eq!(at(&pm, 1, 1), [0, 0, 0, 255]);
        assert_eq!(at(&pm, 39, 1), [255, 255, 255, 255]);
        // The block over the edge is a mix.
        let edge = (20.0 / block).floor() * block;
        let mixed = at(&pm, edge as u32 + 1, 1);
        assert!(mixed[0] > 0 && mixed[0] < 255, "{mixed:?}");
    }

    /// A blur whose edges fall inside pixels covers those pixels whole:
    /// none of them keeps a share of its own colour (review 707).
    #[test]
    fn a_blur_on_fractional_edges_leaves_no_pixel_partly_raw() {
        // A checkerboard: every pixel differs from its neighbours.
        let mut base = plain(64, 32);
        for (i, p) in base.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = if (i % 64 + i / 64).is_multiple_of(2) { 255 } else { 0 };
            *p = [v, v, v, 255];
        }
        let b = Mark { width: Width::Thin, ..mark(Shape::Blur(RectF::new(10.3, 5.3, 20.4, 10.4))) };
        let mut pm = Pixmap::new(64, 32).unwrap();
        draw_mark(&mut pm, &b, 1.0, Xf { k: 1.0, dx: 0.0, dy: 0.0 }, &base, &mut Fonts::new("Inter"));
        let block = Width::Thin.block(1.0) as u32;
        for y in 5..=15 {
            for x in 10..=30 {
                let cell = |v: u32| v / block;
                let first = (cell(x) * block).max(10);
                assert_eq!(at(&pm, x, y), at(&pm, first, y), "{x},{y}: a whole pixel of its block's colour");
            }
        }
    }

    #[test]
    fn text_is_measured_and_drawn() {
        let mut fonts = Fonts::new("Inter");
        let (w, h) = fonts.text_size("Ошибка вёрстки", 22.0);
        assert!(w > 60.0 && h >= 22.0, "{w}×{h}");
        let (w2, h2) = fonts.text_size("Ошибка\nвёрстки", 22.0);
        assert!(h2 > h * 1.5 && w2 < w, "two lines: {w2}×{h2}");
        let t = mark(Shape::Text { at: (5.0, 5.0), text: "Ок".into(), size: (w, h), frame: TextFrame::Plain, tip: None });
        let mut pm = Pixmap::new(120, 60).unwrap();
        draw_mark(&mut pm, &t, 1.0, Xf { k: 1.0, dx: 0.0, dy: 0.0 }, &plain(120, 60), &mut fonts);
        assert!(pm.data().as_chunks::<4>().0.iter().any(|p| p[3] > 200), "something drawn");
    }
}
