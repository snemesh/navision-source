// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The loupe of ⇧⊞4, as CleanShot and Shottr have it: beside the
//! crosshair, one glass card with the pixels under it magnified on a grid
//! (the one it points at framed), and under them where that pixel is (the
//! screen's own pixels), its colour and, while an area is dragged out, the
//! area's size.
//! The compositor draws the pixels between [`ShotScene::under_loupe`] and
//! [`ShotScene::over_loupe`].

use super::ShotScene;
use crate::chrome::Ctx;
use crate::Measure;
use nova_anim::RectF;
use nova_paint::{PlateStyle, TextStyle};
use nova_theme::Color;

/// The loupe's side, logical px.
pub const LOUPE: f32 = 112.0;
/// Pixels of the screen across it: odd, so one is in the middle.
pub const LOUPE_CELLS: u32 = 15;
/// How round its corners are.
pub const LOUPE_RADIUS: f32 = 14.0;
/// How far from the crosshair it stands.
const GAP: f32 = 26.0;
const LINE: f32 = 16.0;
const CHIP_PAD: f32 = 10.0;

/// What the loupe shows, where the pointer is on this output.
#[derive(Debug, Clone, PartialEq)]
pub struct LoupeView {
    /// The crosshair, in the output's logical coordinates.
    pub at: (f32, f32),
    /// The pixel it points at, in the output's physical pixels.
    pub px: (i32, i32),
    /// That pixel's colour.
    pub color: [u8; 3],
    /// The area being dragged out, in physical pixels.
    pub size: Option<(i32, i32)>,
}

/// The card's glass around the pixels and under the lines.
const INSET: f32 = 6.0;
const CARD_RADIUS: f32 = LOUPE_RADIUS + INSET;

/// The card for a loupe with `lines` lines under its pixels: its size.
fn card_size(lines: usize) -> (f32, f32) {
    (LOUPE + 2.0 * INSET, INSET + LOUPE + 6.0 + lines as f32 * LINE + CHIP_PAD)
}

/// Where the card goes: below right of the crosshair, turned over to the
/// other side where the output (`out`) ends.
pub fn place(at: (f32, f32), (w, h): (f32, f32), out: (f32, f32)) -> RectF {
    let x = if at.0 + GAP + w <= out.0 - 4.0 { at.0 + GAP } else { at.0 - GAP - w };
    let y = if at.1 + GAP + h <= out.1 - 4.0 { at.1 + GAP } else { at.1 - GAP - h };
    RectF::new(x.max(4.0), y.max(4.0), w, h)
}

/// The colour as `#RRGGBB`.
pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Lay the loupe out into `scene`: one glass card — its shadow and glass
/// under the pixels; the pixels' rim, the framed middle pixel and the
/// lines (the size being dragged out, where, the colour) over them.
pub(super) fn loupe(c: &mut Ctx, v: &LoupeView, scene: &mut ShotScene, m: &mut dyn Measure) {
    let lines = 2 + usize::from(v.size.is_some());
    let card = place(v.at, card_size(lines), c.input.output);
    let kept = std::mem::take(&mut c.prims);
    let (glass, drops) = (c.glass(CARD_RADIUS), c.glass_drops());
    c.raised("shot-loupe", card, glass, &drops);
    scene.under_loupe = std::mem::take(&mut c.prims);
    let r = RectF::new(card.x + INSET, card.y + INSET, LOUPE, LOUPE);
    // A hairline round the pixels, and the pixel the crosshair is on.
    c.plate("shot-loupe-rim", r, PlateStyle { ring: c.pal().hair, ..PlateStyle::fill(LOUPE_RADIUS, Color::TRANSPARENT, Color::TRANSPARENT) });
    let cell = LOUPE / LOUPE_CELLS as f32;
    let mid = RectF::new(r.x + (LOUPE - cell) / 2.0, r.y + (LOUPE - cell) / 2.0, cell, cell);
    frame(c, "shot-loupe-dark", RectF::new(mid.x - 1.0, mid.y - 1.0, mid.w + 2.0, mid.h + 2.0), Color::rgba(0.0, 0.0, 0.0, 0.7));
    frame(c, "shot-loupe-light", mid, Color::WHITE);
    let st = TextStyle { size: 11.5, weight: 500, color: c.text_color(), mono: true, read: 0, tracking: 0.0, italic: false };
    // One line each: what is being dragged out, where, the colour by its swatch.
    let mut rows: Vec<(String, f32, TextStyle)> = Vec::new();
    if let Some((w, h)) = v.size {
        rows.push((format!("{w} × {h}"), 0.0, TextStyle { weight: 650, ..st }));
    }
    rows.push((format!("{}, {}", v.px.0, v.px.1), 0.0, TextStyle { color: c.text2(), ..st }));
    rows.push((hex(v.color), 16.0, TextStyle { color: c.text2(), ..st }));
    let last = rows.len() - 1;
    let top = r.y + LOUPE + 6.0;
    for (i, (text, indent, style)) in rows.into_iter().enumerate() {
        let y = top + i as f32 * LINE + (LINE - 11.5 * 1.3) / 2.0;
        let x = card.x + CHIP_PAD + indent;
        if i == last {
            let swatch = RectF::new(card.x + CHIP_PAD, y + (11.5 * 1.3 - 10.0) / 2.0, 10.0, 10.0);
            let [r8, g8, b8] = v.color;
            let fill = Color::rgba(r8 as f32 / 255.0, g8 as f32 / 255.0, b8 as f32 / 255.0, 1.0);
            c.plate("shot-loupe-swatch", swatch, PlateStyle { ring: c.pal().hair, ..PlateStyle::fill(3.0, fill, fill) });
        }
        let room = card.x + card.w - CHIP_PAD - x;
        let text = if m.text_width(&text, &style) > room { m.ellipsize(&text, room, &style) } else { text };
        c.text((x, y), text, style);
    }
    scene.over_loupe = std::mem::replace(&mut c.prims, kept);
    scene.loupe = Some(r);
}

/// A frame of 1.5 px inside `r`.
fn frame(c: &mut Ctx, id: &str, r: RectF, color: Color) {
    let w = 1.5;
    for (i, l) in [RectF::new(r.x, r.y, r.w, w), RectF::new(r.x, r.y + r.h - w, r.w, w), RectF::new(r.x, r.y, w, r.h), RectF::new(r.x + r.w - w, r.y, w, r.h)].into_iter().enumerate() {
        c.plate(format!("{id}-{i}"), l, PlateStyle::fill(0.0, color, color));
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;
    use super::*;

    #[test]
    fn the_loupe_stands_beside_the_crosshair_and_turns_over_at_the_edges() {
        let out = (1920.0, 1080.0);
        let size = card_size(2);
        let r = place((500.0, 400.0), size, out);
        assert_eq!((r.x, r.y), (500.0 + GAP, 400.0 + GAP));
        let corner = place((1900.0, 1070.0), size, out);
        assert!(corner.x + corner.w < 1900.0 && corner.y + corner.h < 1070.0, "{corner:?}");
        assert_eq!(hex([28, 28, 30]), "#1C1C1E");
    }

    #[test]
    fn the_picker_shows_the_loupe_with_where_and_what_colour_and_the_size_while_dragging() {
        let theme = theme();
        let input = input(&theme);
        let mut p = picker(ShotKind::Quick, ShotMode::Area);
        p.loupe = Some(LoupeView { at: (300.0, 200.0), px: (600, 400), color: [255, 59, 48], size: None });
        let scene = build_shot(&input, &ShotView { picker: Some(p), ..Default::default() }, &mut Mono);
        let r = scene.loupe.expect("where the compositor puts the pixels");
        assert_eq!((r.w, r.h), (LOUPE, LOUPE));
        assert!(scene.under_loupe.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "shot-loupe")), "one glass card under the pixels");
        let card = scene.under_loupe.iter().find_map(|p| if let Prim::Plate { rect, .. } = p { Some(*rect) } else { None }).unwrap();
        assert!(card.x < r.x && card.y < r.y && card.y + card.h > r.y + r.h + 30.0, "the lines are on the card, under the pixels");
        let all: Vec<String> = scene.over_loupe.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect();
        assert_eq!(all, ["600, 400", "#FF3B30"]);
        let mut p = picker(ShotKind::Quick, ShotMode::Area);
        p.loupe = Some(LoupeView { at: (300.0, 200.0), px: (600, 400), color: [0, 0, 0], size: Some((800, 600)) });
        let scene = build_shot(&input, &ShotView { picker: Some(p), ..Default::default() }, &mut Mono);
        assert!(scene.over_loupe.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "800 × 600")));
        // Without one, nothing of it.
        let scene = build_shot(&input, &ShotView { picker: Some(picker(ShotKind::Quick, ShotMode::Area)), ..Default::default() }, &mut Mono);
        assert!(scene.loupe.is_none() && scene.over_loupe.is_empty());
    }
}
