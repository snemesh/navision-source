// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pictures given with the message being typed, as tiles over the
//! composer (as Claude Code shows them): a row of rounded squares with the
//! picture's middle, which open it bigger, each with × in its corner to
//! take it off before sending. A picture still being written down or
//! decoded stands as a placeholder tile; pictures past the row are counted
//! on its last tile. Their thumbnails come from the worker (`thumbs`).

use super::{BrainAction, B};
use crate::thumbs::Thumb;
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_paint::{Icon, PlateStyle};
use nova_theme::Color;
use std::path::Path;

/// A tile's side and the round of its corners.
pub(super) const TILE: f32 = 56.0;
const RADIUS: f32 = 10.0;
/// The gap between tiles, and under the row.
const GAP: f32 = 8.0;
/// The × in a tile's corner: its disc, and the room it takes clicks in.
const CLOSE: f32 = 18.0;
const CLOSE_HIT: f32 = 24.0;

/// What a tile shows: a picture of the draft (its index there) or one
/// still being written down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Tile<'a> {
    Picture { index: usize, path: &'a Path },
    Writing,
}

/// How many tiles a row `width` wide holds.
fn fits(width: f32) -> usize {
    (((width + GAP) / (TILE + GAP)).floor() as usize).max(1)
}

/// The height the row of `count` tiles takes (with the gap under it); 0
/// without tiles.
pub(super) fn height(count: usize) -> f32 {
    if count == 0 { 0.0 } else { TILE + GAP }
}

/// Draw `tiles` in a row from (`x`, `top`), `width` wide.
pub(super) fn draw(b: &mut B, tiles: &[Tile], x: f32, top: f32, width: f32, m: &mut dyn Measure) {
    let shown = tiles.len().min(fits(width));
    let hidden = tiles.len() - shown;
    for (k, tile) in tiles[..shown].iter().enumerate() {
        let r = RectF::new(x + k as f32 * (TILE + GAP), top, TILE, TILE);
        let more = if k + 1 == shown { hidden } else { 0 };
        match *tile {
            Tile::Picture { index, path } => picture(b, r, index, path, more, m),
            Tile::Writing => placeholder(b, r, more, m),
        }
    }
}

fn picture(b: &mut B, r: RectF, index: usize, path: &Path, more: usize, m: &mut dyn Measure) {
    match b.tile(path, TILE, RADIUS) {
        Thumb::Ready(bitmap) => {
            let drops = nova_paint::recipe::chip_drops(b.p);
            b.drops("tile", r, RADIUS, &drops);
            b.out.push(Prim::Bitmap { rect: r, bitmap, src: None });
            let ring = PlateStyle { ring: b.p.hair, ..PlateStyle::fill(RADIUS, Color::TRANSPARENT, Color::TRANSPARENT) };
            b.plate("tile-ring", r, ring);
        }
        Thumb::Loading | Thumb::Failed => blank(b, r),
    }
    b.hit(r, BrainAction::Open(path.to_string_lossy().into_owned()));
    if more > 0 {
        count(b, r, more, m);
    }
    close(b, r, index);
}

/// A picture being written down: the plate and the glyph, no ×.
fn placeholder(b: &mut B, r: RectF, more: usize, m: &mut dyn Measure) {
    blank(b, r);
    if more > 0 {
        count(b, r, more, m);
    }
}

fn blank(b: &mut B, r: RectF) {
    b.raised("tile", r, RADIUS);
    let g = 20.0;
    b.icon(RectF::new(r.x + (r.w - g) / 2.0, r.y + (r.h - g) / 2.0, g, g), Icon::Image, b.text2());
}

/// «+N» over the last tile: the pictures past the row.
fn count(b: &mut B, r: RectF, more: usize, m: &mut dyn Measure) {
    let veil = Color::rgba(0.0, 0.0, 0.0, 0.45);
    b.plate("tile-more", r, PlateStyle::fill(RADIUS, veil, veil));
    let st = b.ts(15.0, 600, Color::WHITE);
    let label = format!("+{more}");
    let w = m.text_width(&label, &st);
    b.line(r.x + (r.w - w) / 2.0, r.y, r.h, label, st);
}

/// The × in the top right corner of tile `r`, which takes picture `index`
/// off; it takes clicks over the tile's own.
fn close(b: &mut B, r: RectF, index: usize) {
    let disc = RectF::new(r.x + r.w - CLOSE - 3.0, r.y + 3.0, CLOSE, CLOSE);
    let dark = Color::rgba(0.0, 0.0, 0.0, 0.55);
    let style = PlateStyle { ring: Color::WHITE.with_alpha(0.35), ..PlateStyle::fill(CLOSE / 2.0, dark, dark) };
    b.plate("tile-close", disc, style);
    b.icon(RectF::new(disc.x + 5.0, disc.y + 5.0, 8.0, 8.0), Icon::Close, Color::WHITE);
    let (cx, cy) = (disc.x + CLOSE / 2.0, disc.y + CLOSE / 2.0);
    let hit = RectF::new(cx - CLOSE_HIT / 2.0, cy - CLOSE_HIT / 2.0, CLOSE_HIT, CLOSE_HIT);
    b.hit(within(hit, r), BrainAction::Unattach(index));
}

/// `hit` cut to the tile `r`: the × never takes clicks off it.
fn within(hit: RectF, r: RectF) -> RectF {
    let (x0, y0) = (hit.x.max(r.x), hit.y.max(r.y));
    let (x1, y1) = ((hit.x + hit.w).min(r.x + r.w), (hit.y + hit.h).min(r.y + r.h));
    RectF::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbs::Thumbs;
    use nova_paint::TextStyle;
    use nova_theme::{Mode, Theme};
    use std::path::PathBuf;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    #[test]
    fn a_row_holds_what_fits_and_counts_the_rest() {
        assert_eq!(fits(56.0), 1);
        assert_eq!(fits(56.0 * 3.0 + 8.0 * 2.0), 3);
        assert_eq!(fits(10.0), 1, "one at least");
        assert_eq!((height(0), height(4)), (0.0, TILE + GAP));
    }

    #[test]
    fn tiles_show_the_pictures_open_them_and_take_them_off() {
        let dir = std::env::temp_dir().join(format!("nova-brain-tiles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths: Vec<PathBuf> = (0..5).map(|i| dir.join(format!("{i}.png"))).collect();
        for p in &paths {
            let mut png = Vec::new();
            let mut enc = png::Encoder::new(&mut png, 120, 60);
            enc.set_color(png::ColorType::Rgba);
            enc.write_header().unwrap().write_image_data(&[90u8; 120 * 60 * 4]).unwrap();
            std::fs::write(p, png).unwrap();
        }
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let wake = nova_app::prints::waker();
        let mut thumbs = Thumbs::new(wake.clone());
        let mut tiles: Vec<Tile> = paths.iter().enumerate().map(|(index, path)| Tile::Picture { index: index + 1, path }).collect();
        tiles.push(Tile::Writing);
        let draw_in = |thumbs: &mut Thumbs, width: f32| {
            let (mut out, mut hits) = (Vec::new(), Vec::new());
            let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: Some(thumbs), rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
            draw(&mut b, &tiles, 0.0, 0.0, width, &mut Mono);
            (out, hits)
        };
        let (out, hits) = draw_in(&mut thumbs, 600.0);
        assert!(!out.iter().any(|p| matches!(p, Prim::Bitmap { .. })), "not decoded yet: placeholders");
        assert_eq!(hits.iter().filter(|h| matches!(h.action, BrainAction::Unattach(_))).count(), 5, "the one being written has no ×");
        // Decoded on the worker, a job of the window.
        nova_app::prints::rest(&wake);
        thumbs.pump();
        let (out, hits) = draw_in(&mut thumbs, 600.0);
        let rects: Vec<RectF> = out.iter().filter_map(|p| if let Prim::Bitmap { rect, .. } = p { Some(*rect) } else { None }).collect();
        assert_eq!(rects.len(), 5);
        assert_eq!((rects[0], rects[1].x), (RectF::new(0.0, 0.0, TILE, TILE), TILE + GAP), "square tiles in a row");
        // The × of the first tile lies over its Open; the later hit wins (hits are reversed before use).
        let first: Vec<&BrainAction> = hits.iter().filter(|h| h.rect.x < TILE && h.rect.x + h.rect.w > TILE - 10.0 && h.rect.y < 10.0).map(|h| &h.action).collect();
        assert_eq!(first, [&BrainAction::Open(paths[0].to_string_lossy().into_owned()), &BrainAction::Unattach(1)]);
        assert!(hits.iter().all(|h| h.rect.x + h.rect.w <= 600.0 && h.rect.y >= 0.0), "nothing takes clicks off the tiles");
        // Two fit: the second counts the four past it.
        let (out, hits) = draw_in(&mut thumbs, TILE * 2.0 + GAP);
        let said: Vec<&str> = out.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert_eq!(said, ["+4"]);
        assert_eq!(hits.iter().filter(|h| matches!(h.action, BrainAction::Unattach(_))).count(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
