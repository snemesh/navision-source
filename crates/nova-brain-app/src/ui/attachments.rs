// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files given with a message, as drawn: over the composer pictures as
//! tiles (`tiles`) and other files as chips (a glyph, the file's name and
//! × to take it off), the highlight over the chat while files are dragged over it, and
//! the files under a user message in the transcript (its pictures are a
//! gallery, `transcript::shots`). A thumbnail opens its picture: a PNG in
//! «Разметка», others in the default viewer. Thumbnails are made off this thread (`thumbs`);
//! until one is ready a placeholder stands in.

use crate::words::ui as w;
use super::tiles::{self, Tile};
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::attach::{Attachment, Attachments, Kind};
use nova_paint::{Icon, PlateStyle, TextStyle};

/// Height of a chip, and the gap between chips and rows.
pub(super) const CHIP_H: f32 = 28.0;
const GAP: f32 = 6.0;
/// The widest chip; a longer name is shortened.
const CHIP_MAX: f32 = 240.0;
/// Rows of chips at most; files past them are counted on the last chip.
const MAX_ROWS: usize = 3;
/// Room around the name: glyph and its margins on the left, × on the right.
const LEFT: f32 = 10.0 + 14.0 + 6.0;
const RIGHT: f32 = 26.0;

/// A chip as laid out: which file, where (from the chips' top left) and
/// how wide.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Chip {
    pub index: usize,
    pub x: f32,
    pub row: usize,
    pub w: f32,
}

/// Lay chips of names `widths` wide into rows `width` wide; at most
/// [`MAX_ROWS`] rows. Returns the chips that fit and the rows they take.
pub(super) fn lay_out(widths: &[f32], width: f32) -> (Vec<Chip>, usize) {
    let mut chips = Vec::new();
    let (mut x, mut row) = (0.0, 0);
    for (index, name_w) in widths.iter().enumerate() {
        let w = (LEFT + name_w + RIGHT).min(CHIP_MAX).min(width);
        if x > 0.0 && x + w > width {
            row += 1;
            x = 0.0;
        }
        if row == MAX_ROWS {
            break;
        }
        chips.push(Chip { index, x, row, w });
        x += w + GAP;
    }
    let rows = chips.last().map_or(0, |c| c.row + 1);
    (chips, rows)
}

fn style(b: &B) -> TextStyle {
    b.ts(12.5, 500, b.text1())
}

fn icon(kind: Kind) -> Icon {
    match kind {
        Kind::Image => Icon::Image,
        Kind::File => Icon::File,
    }
}

/// The draft's pictures as tiles (those being written down last), and its
/// other files with their index in the draft.
fn split(files: &Attachments) -> (Vec<Tile<'_>>, Vec<(usize, &Attachment)>) {
    let (mut pictures, mut others) = (Vec::new(), Vec::new());
    for (index, file) in files.list().iter().enumerate() {
        match file.kind {
            Kind::Image => pictures.push(Tile::Picture { index, path: &file.path }),
            Kind::File => others.push((index, file)),
        }
    }
    pictures.extend(std::iter::repeat_n(Tile::Writing, files.pending()));
    (pictures, others)
}

/// The height the tiles and chips of `files` take over a composer `width`
/// wide (with the gap under them); 0 without files.
pub(super) fn chips_height(b: &B, files: &Attachments, width: f32, m: &mut dyn Measure) -> f32 {
    let (pictures, others) = split(files);
    let st = style(b);
    let widths: Vec<f32> = others.iter().map(|(_, f)| m.text_width(&f.name(), &st)).collect();
    let (_, rows) = lay_out(&widths, width);
    tiles::height(pictures.len()) + rows as f32 * (CHIP_H + GAP) + if rows > 0 || !pictures.is_empty() { 2.0 } else { 0.0 }
}

/// Draw the tiles of the pictures of `files` and under them the chips of
/// the others in rows from (`x`, `top`), `width` wide. Their × takes a
/// file off ([`BrainAction::Unattach`]); the rest of a chip does nothing,
/// so the composer keeps the keyboard.
pub(super) fn chips(b: &mut B, files: &Attachments, x: f32, top: f32, width: f32, m: &mut dyn Measure) {
    let (pictures, others) = split(files);
    tiles::draw(b, &pictures, x, top, width, m);
    let top = top + tiles::height(pictures.len());
    let st = style(b);
    let widths: Vec<f32> = others.iter().map(|(_, f)| m.text_width(&f.name(), &st)).collect();
    let (laid, _) = lay_out(&widths, width);
    let hidden = others.len() - laid.len();
    for (k, chip) in laid.iter().enumerate() {
        let (index, file) = others[chip.index];
        let r = RectF::new(x + chip.x, top + chip.row as f32 * (CHIP_H + GAP), chip.w, CHIP_H);
        b.raised("attach", r, CHIP_H / 2.0);
        b.icon(RectF::new(r.x + 10.0, r.y + (CHIP_H - 14.0) / 2.0, 14.0, 14.0), Icon::File, b.text2());
        let mut name = file.name();
        if hidden > 0 && k + 1 == laid.len() {
            name = w::and_more(&name, hidden);
        }
        b.line(r.x + LEFT, r.y, CHIP_H, m.ellipsize(&name, r.w - LEFT - RIGHT, &st), st);
        let close = RectF::new(r.x + r.w - RIGHT, r.y + (CHIP_H - 20.0) / 2.0, 20.0, 20.0);
        b.icon(RectF::new(close.x + 5.0, close.y + 5.0, 10.0, 10.0), Icon::Close, b.text2());
        b.hit(close, BrainAction::Unattach(index));
    }
}

/// The highlight over `area` while files are dragged over the window.
pub(super) fn drop_target(b: &mut B, area: RectF, m: &mut dyn Measure) {
    let accent = b.theme.accent.nova;
    let fill = accent.with_alpha(if b.dark { 0.16 } else { 0.10 });
    let style = PlateStyle { ring: accent.with_alpha(0.7), ..PlateStyle::fill(18.0, fill, fill) };
    b.plate("drop", area, style);
    let st = b.ts(15.0, 600, b.text1());
    let label = w::drop_to_attach();
    let w = m.text_width(label, &st);
    let cy = area.y + area.h / 2.0;
    b.icon(RectF::new(area.x + (area.w - 32.0) / 2.0, cy - 44.0, 32.0, 32.0), Icon::Download, accent);
    b.line(area.x + (area.w - w) / 2.0, cy, 24.0, label, st);
}

/// A file under a user message in the transcript: its glyph and name.
/// How wide [`attached`] draws the file at `path` in a row `room` wide.
pub(super) fn attached_width(b: &B, path: &str, room: f32, m: &mut dyn Measure) -> f32 {
    let st = b.ts(12.5, 500, b.text2());
    (m.text_width(&Attachment::new(path.into()).name(), &st) + 44.0).min(room)
}

pub(super) fn attached(b: &mut B, r: RectF, path: &str, m: &mut dyn Measure) {
    let file = Attachment::new(path.into());
    let st = b.ts(12.5, 500, b.text2());
    b.icon(RectF::new(r.x + 16.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0), icon(file.kind), b.text2());
    b.line(r.x + 16.0 + 20.0, r.y, r.h, m.ellipsize(&file.name(), r.w - 40.0, &st), st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_wrap_into_rows_and_stop_at_three() {
        let (chips, rows) = lay_out(&[40.0, 40.0, 40.0], 300.0);
        // 30 + 40 + 26 = 96 wide each: three in a row of 300 need 300.
        assert_eq!(chips.iter().map(|c| (c.row, c.x)).collect::<Vec<_>>(), [(0, 0.0), (0, 102.0), (0, 204.0)]);
        assert_eq!(rows, 1);
        let (chips, rows) = lay_out(&[40.0; 4], 300.0);
        assert_eq!((chips[3].row, chips[3].x, rows), (1, 0.0, 2));
        let (chips, rows) = lay_out(&[1000.0; 5], 300.0);
        assert_eq!((chips.len(), rows), (3, 3), "a long name is shortened; rows stop at three");
        assert!(chips.iter().all(|c| c.w <= CHIP_MAX));
        assert_eq!(lay_out(&[], 300.0), (Vec::new(), 0));
    }

    #[test]
    fn pictures_are_tiles_and_files_chips() {
        use nova_app::Prim;
        use crate::thumbs::Thumbs;
        use nova_theme::{Mode, Theme};
        struct Mono;
        impl Measure for Mono {
            fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
                text.chars().count() as f32 * style.size * 0.55
            }
        }
        let dir = std::env::temp_dir().join(format!("nova-brain-chip-thumb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("shot.png");
        let mut png = Vec::new();
        let mut enc = png::Encoder::new(&mut png, 60, 30);
        enc.set_color(png::ColorType::Rgba);
        enc.write_header().unwrap().write_image_data(&[90u8; 60 * 30 * 4]).unwrap();
        std::fs::write(&path, png).unwrap();
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let wake = nova_app::prints::waker();
        let mut thumbs = Thumbs::new(wake.clone());
        let mut files = Attachments::default();
        files.add(dir.join("notes.txt"));
        files.add(path.clone());
        let draw = |thumbs: &mut Thumbs| {
            let (mut out, mut hits) = (Vec::new(), Vec::new());
            let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: Some(thumbs), rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
            chips(&mut b, &files, 0.0, 0.0, 400.0, &mut Mono);
            (out, hits)
        };
        let (out, _) = draw(&mut thumbs);
        assert!(!out.iter().any(|p| matches!(p, Prim::Bitmap { .. })), "not decoded yet: placeholders");
        // Decoded on the worker, a job of the window.
        nova_app::prints::rest(&wake);
        thumbs.pump();
        let (out, hits) = draw(&mut thumbs);
        let bitmaps: Vec<RectF> = out.iter().filter_map(|p| if let Prim::Bitmap { rect, .. } = p { Some(*rect) } else { None }).collect();
        assert_eq!(bitmaps.len(), 1, "the tile's");
        assert_eq!((bitmaps[0].w, bitmaps[0].h), (tiles::TILE, tiles::TILE), "the tile is square");
        // The file's chip stands under the tiles and takes the file (index 0) off.
        let chip_x = hits.iter().find(|h| h.action == BrainAction::Unattach(0)).map(|h| h.rect.y);
        assert!(chip_x.is_some_and(|y| y >= tiles::TILE), "the file's chip under the row: {chip_x:?}");
        assert!(hits.iter().any(|h| h.action == BrainAction::Unattach(1)), "the picture's × takes it off");
        let b = B { out: &mut Vec::new(), hits: &mut Vec::new(), p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
        assert_eq!(chips_height(&b, &files, 400.0, &mut Mono), tiles::TILE + 8.0 + CHIP_H + GAP + 2.0);
        assert_eq!(chips_height(&b, &Attachments::default(), 400.0, &mut Mono), 0.0);
        let opens = hits.iter().filter(|h| h.action == BrainAction::Open(path.to_string_lossy().into_owned())).count();
        assert_eq!(opens, 1, "the tile opens the picture");
        let _ = std::fs::remove_dir_all(dir);
    }
}
