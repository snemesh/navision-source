// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Colour and weight as macOS Markup offers them: one button each in the
//! toolbar showing what is chosen — a colour well, a line of the weight —
//! and a popover under it with the choices (keys 1–6 still pick colours).

use crate::{
    style_menu::{Row, Samples, SAMPLE},
    ui::{Act, Ui},
};
use nova_anim::RectF;
use nova_app::Prim;
use nova_paint::{Icon, PlateStyle, ShadowStyle};
use nova_shot::{Rgba, Width, PALETTE};
use nova_theme::Color;

/// A well's button, logical px.
pub const WELL_W: f32 = 46.0;
/// A swatch in the popover, and the room around it.
const SWATCH: f32 = 26.0;
const CELL: f32 = 38.0;
const PAD: f32 = 8.0;
/// The ring around the chosen colour: 1.5 px, 3 px off the swatch.
const RING: f32 = 1.5;
const RING_GAP: f32 = 3.0;

fn rgb(c: Rgba) -> Color {
    let [r, g, b, a] = c.0;
    Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0)
}

impl Ui<'_> {
    /// The colour well at `x`: the colour as a disc, a chevron for its
    /// popover; lit while the popover is open.
    pub(crate) fn color_well(&mut self, x: f32, mid: f32, color: Rgba, open: bool) -> f32 {
        let b = RectF::new(x, mid - 18.0, WELL_W, 36.0);
        self.well_plate(b, open);
        self.swatch(RectF::new(b.x + 8.0, mid - 10.0, 20.0, 20.0), rgb(color), false);
        self.icon(RectF::new(b.x + 31.0, mid - 4.5, 9.0, 9.0), Icon::ChevronDown, self.p.text_secondary);
        self.hit(b, Act::Colors);
        x + WELL_W
    }

    /// The weight's button at `x`: a line of that weight in the colour.
    pub(crate) fn width_well(&mut self, x: f32, mid: f32, width: Width, color: Rgba, open: bool) -> f32 {
        let b = RectF::new(x, mid - 18.0, WELL_W, 36.0);
        self.well_plate(b, open);
        let h = line_h(width);
        let ink = rgb(color);
        self.plate("width-line", RectF::new(b.x + 9.0, mid - h / 2.0, 20.0, h), PlateStyle::fill(h / 2.0, ink, ink));
        self.icon(RectF::new(b.x + 31.0, mid - 4.5, 9.0, 9.0), Icon::ChevronDown, self.p.text_secondary);
        self.hit(b, Act::Widths);
        x + WELL_W
    }

    fn well_plate(&mut self, b: RectF, open: bool) {
        if open {
            let (style, drops) = (self.chip(11.0), self.chip_drops());
            self.raised("well-on", b, style, &drops);
        } else {
            self.lit(b, 11.0);
        }
    }

    /// A swatch as the kit's `.sw`: a light top edge, a hairline and a
    /// short shadow of its own colour; `on`: a halo of its colour pulled
    /// toward the text around it.
    fn swatch(&mut self, dot: RectF, fill: Color, on: bool) {
        if on {
            let around = RectF::new(dot.x - RING_GAP, dot.y - RING_GAP, dot.w + 2.0 * RING_GAP, dot.h + 2.0 * RING_GAP);
            let style = ShadowStyle { radius: around.w / 2.0, offset_y: 0.0, blur: 0.0, spread: RING, color: fill.mix_oklab(self.p.text, 0.2) };
            let id = self.id("swatch-on");
            self.out.push(Prim::Shadow { id, frame: around, style });
        }
        let k = dot.w / 28.0;
        let drops = [(0.0, 0.0, 0.5, Color::rgba(0.0, 0.0, 0.0, 0.15)), (4.0 * k, 10.0 * k, -5.0 * k, fill)];
        self.raised("swatch", dot, PlateStyle { rim: Color::WHITE.with_alpha(0.4), ..PlateStyle::fill(dot.w / 2.0, fill, fill) }, &drops);
    }

    /// The colours in a glass popover under `anchor`, the chosen one ringed.
    pub(crate) fn color_popover(&mut self, anchor: RectF, chosen: Rgba, body: (f32, f32)) {
        self.hit(RectF::new(0.0, 0.0, body.0, body.1), Act::MenuAway);
        let w = 2.0 * PAD + PALETTE.len() as f32 * CELL;
        let x = (anchor.x + anchor.w / 2.0 - w / 2.0).round().clamp(6.0, (body.0 - w - 6.0).max(6.0));
        let r = RectF::new(x, anchor.y + anchor.h + 10.0, w, CELL + 2.0 * PAD);
        let (fill, drops) = (self.p.solid_window.with_alpha(1.0), self.glass_drops());
        let plate = PlateStyle { rim: self.p.rim, ring: self.p.hair_soft, ..PlateStyle::fill(18.0, fill, fill) };
        self.raised("colors", r, plate, &drops);
        self.hit(r, Act::Bar);
        for (i, (_, c)) in PALETTE.iter().enumerate() {
            let cell = RectF::new(r.x + PAD + i as f32 * CELL, r.y + PAD, CELL, CELL);
            self.lit(cell, CELL / 2.0);
            let dot = RectF::new(cell.x + (CELL - SWATCH) / 2.0, cell.y + (CELL - SWATCH) / 2.0, SWATCH, SWATCH);
            self.swatch(dot, rgb(*c), *c == chosen);
            self.hit(cell, Act::Color(i));
        }
    }
}

/// How thick a weight's line is drawn in its button.
fn line_h(w: Width) -> f32 {
    match w {
        Width::Thin => 2.0,
        Width::Medium => 3.5,
        Width::Thick => 6.0,
    }
}

/// The weights as rows of the style menu: a line of each in the colour.
pub fn width_rows(chosen: Width, color: Rgba, samples: &mut Samples<Width>, scale: f64) -> Vec<Row> {
    Width::ALL
        .into_iter()
        .map(|w| {
            let sample = samples.get(w, color, scale, |pm| line(pm, w, color, scale));
            let name = match w {
                Width::Thin => "Тонкая",
                Width::Medium => "Средняя",
                Width::Thick => "Толстая",
            };
            Row { act: Act::Width(w), name, on: w == chosen, sample, apart: false }
        })
        .collect()
}

/// A rounded line of weight `w` across a sample.
fn line(pm: &mut tiny_skia::Pixmap, w: Width, color: Rgba, scale: f64) {
    let s = scale as f32;
    let h = line_h(w) * s;
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(8.0 * s, SAMPLE.1 / 2.0 * s);
    pb.line_to((SAMPLE.0 - 8.0) * s, SAMPLE.1 / 2.0 * s);
    let Some(path) = pb.finish() else { return };
    let mut paint = tiny_skia::Paint::default();
    let [r, g, b, a] = color.0;
    paint.set_color_rgba8(r, g, b, a);
    paint.anti_alias = true;
    let stroke = tiny_skia::Stroke { width: h, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
    pm.stroke_path(&path, &paint, &stroke, tiny_skia::Transform::identity(), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weights_are_rows_of_lines_the_chosen_ticked() {
        let rows = width_rows(Width::Thick, PALETTE[0].1, &mut Samples::default(), 1.0);
        assert_eq!(rows.iter().map(|r| r.act).collect::<Vec<_>>(), Width::ALL.map(Act::Width).to_vec());
        assert_eq!(rows.iter().filter(|r| r.on).map(|r| r.act).collect::<Vec<_>>(), [Act::Width(Width::Thick)]);
        let px = &rows[2].sample.rgba;
        assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] == 255), "the line is drawn");
        assert!(line_h(Width::Thin) < line_h(Width::Medium) && line_h(Width::Medium) < line_h(Width::Thick));
    }

    #[test]
    fn the_wells_open_their_popovers_and_a_pick_closes_them() {
        use crate::{style_menu::Popover, window::tests::{draw, window}};
        use nova_app::{App, Cx};
        let (mut w, path) = window();
        draw(&mut w);
        w.act(&mut Cx::default(), Act::Colors);
        assert_eq!(w.style_menu, Some(Popover::Colors));
        draw(&mut w);
        assert!((0..PALETTE.len()).all(|i| w.hits_for(Act::Color(i)).is_some()), "every colour in the popover");
        w.act(&mut Cx::default(), Act::Color(3));
        assert!(w.style_menu.is_none());
        assert_eq!(w.doc.as_ref().unwrap().color, PALETTE[3].1);
        w.act(&mut Cx::default(), Act::Widths);
        draw(&mut w);
        assert!(w.hits_for(Act::Width(Width::Thick)).is_some());
        w.act(&mut Cx::default(), Act::Widths);
        assert!(w.style_menu.is_none(), "a second click closes it");
        assert!(!w.title().is_empty());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
