// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Item art that shows what a file holds, as Finder does: a photo, a
//! PDF's first page, a video's frame in place of the icon when the file
//! has a thumbnail (`nova_files` makes it in the background; the icon
//! stands in until then), drawn at the window's own pixels, a photo or
//! a page with a hairline around it; everything else is the icon [`F::art`] draws.

use super::F;
use nova_anim::RectF;
use nova_app::Prim;
use nova_files::{ops::Picture, Entry, FilesApp};
use nova_paint::{Bitmap, PlateStyle};
use nova_theme::Color;
use std::{cell::RefCell, collections::HashMap, sync::Arc};

/// Bitmaps kept for thumbnails, so the GPU keeps their textures from
/// frame to frame. Why this many: about the thumbnails a few screens of a
/// grid draw. What it cuts: one drawn again past it gets a new bitmap,
/// and its pixels go up to the GPU once more.
const KEPT: usize = 600;

/// Bitmaps by their pixels' address, with when each was last drawn; the clock.
type Kept = (HashMap<usize, (Bitmap, u64)>, u64);

thread_local! {
    /// A thumbnail's bitmap by its pixels' address, and when it was last
    /// drawn. The bitmap holds those pixels, so the address is not taken
    /// by other ones while it is here.
    static BITMAPS: RefCell<Kept> = RefCell::new((HashMap::new(), 0));
}

/// The bitmap of `p`, the same one while `p` is.
pub(super) fn bitmap(p: &Picture) -> Bitmap {
    let key = Arc::as_ptr(&p.rgba) as usize;
    BITMAPS.with(|b| {
        let (map, clock) = &mut *b.borrow_mut();
        *clock += 1;
        let now = *clock;
        if let Some((bitmap, used)) = map.get_mut(&key) {
            *used = now;
            return bitmap.clone();
        }
        if map.len() >= KEPT {
            // The half drawn longest ago goes.
            let mut uses: Vec<u64> = map.values().map(|(_, u)| *u).collect();
            uses.sort_unstable();
            let cut = uses[uses.len() / 2];
            map.retain(|_, (_, u)| *u > cut);
        }
        let bitmap = Bitmap::shared(p.width, p.height, p.rgba.clone());
        map.insert(key, (bitmap.clone(), now));
        bitmap
    })
}

/// Where a picture of `w`×`h` px goes in the `size` box at (`x`, `y`):
/// fitted to it (a picture smaller than the box stays its own size),
/// centred.
fn placed(w: u32, h: u32, scale: f32, x: f32, y: f32, size: f32) -> RectF {
    let (pw, ph) = (w as f32 / scale, h as f32 / scale);
    let k = (size / pw.max(ph)).min(1.0);
    let (pw, ph) = (pw * k, ph * k);
    RectF::new(x + (size - pw) / 2.0, y + (size - ph) / 2.0, pw, ph)
}

/// Whether `p` fills its rectangle: its four corners are opaque.
fn solid(p: &Picture) -> bool {
    let (w, h) = (p.width as usize, p.height as usize);
    let alpha = |x: usize, y: usize| p.rgba.get((y * w + x) * 4 + 3).copied().unwrap_or(0);
    w > 0 && h > 0 && [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].iter().all(|&(x, y)| alpha(x, y) == 255)
}

/// The art of `e` in a `size` box: its thumbnail, else its icon.
pub(super) fn art(f: &mut F, app: &mut FilesApp, e: &Entry, x: f32, y: f32, size: f32) {
    let Some(p) = app.thumb(e, size) else {
        return f.art(e, x, y, size);
    };
    let rect = placed(p.width, p.height, app.scale() as f32, x, y, size);
    if size >= 32.0 && solid(&p) {
        // A hairline just outside a photo or a page, as Finder frames them;
        // a picture with a clear ground (an icon, a logo) stands free.
        let line = if f.dark { Color::WHITE.with_alpha(0.18) } else { Color::rgba(0.0, 0.0, 0.0, 0.14) };
        f.plate("thumb", rect, PlateStyle { outline: line, ..PlateStyle::FLAT });
    }
    f.out.push(Prim::Bitmap { rect, bitmap: bitmap(&p), src: None });
    if e.hidden {
        // Faded, as a hidden item's icon is.
        f.veil(rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_fitted_and_centred_in_its_box() {
        // 224×112 px at scale 2 is 112×56 logical: it fits a 56 box at half.
        let r = placed(224, 112, 2.0, 10.0, 20.0, 56.0);
        assert_eq!((r.x, r.y, r.w, r.h), (10.0, 34.0, 56.0, 28.0));
        // A small picture keeps its size.
        let r = placed(16, 16, 1.0, 0.0, 0.0, 56.0);
        assert_eq!((r.x, r.w), (20.0, 16.0));
    }

    #[test]
    fn only_a_picture_that_fills_its_rectangle_is_framed() {
        let photo = Picture { width: 2, height: 2, rgba: Arc::new([9, 9, 9, 255].repeat(4)) };
        assert!(solid(&photo));
        let mut clear = [9, 9, 9, 255].repeat(4);
        clear[3] = 0;
        assert!(!solid(&Picture { width: 2, height: 2, rgba: Arc::new(clear) }), "an icon's clear corner");
    }

    #[test]
    fn a_picture_keeps_its_bitmap() {
        let p = Picture { width: 1, height: 1, rgba: Arc::new(vec![0; 4]) };
        assert_eq!(bitmap(&p), bitmap(&p));
        let q = Picture { width: 1, height: 1, rgba: Arc::new(vec![0; 4]) };
        assert_ne!(bitmap(&p), bitmap(&q));
    }
}
