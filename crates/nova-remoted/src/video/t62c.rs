// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T62c (3): the check of a region's tiles holds a hash a
//! tile, not a copy of the region (a 4K film over the whole screen kept
//! 3840×2160×4 ≈ 33 MB a window, read, compared and written again every
//! frame).
//!
//! The contract `video/mod.rs` is held to: [`Seen::bytes`] — what the
//! check holds, itself and on the heap; [`changed_tiles`] as before: the
//! tiles of the rectangle that differ from the last call's (all of them
//! for a new rectangle), only the rectangle's pixels counted.

use super::*;

/// The most the check of one region may hold: a hash a tile of a 4K
/// region is about 2000 × 8 B.
const MOST: usize = 64 << 10;

const W4K: u32 = 3840;
const H4K: u32 = 2160;
const STRIDE: usize = W4K as usize * 4;

fn screen() -> Vec<u8> {
    vec![0x40; STRIDE * H4K as usize]
}

/// Pixel (`x`, `y`) of the 4K rows `px` one shade brighter.
fn touch(px: &mut [u8], x: u32, y: u32) {
    let at = y as usize * STRIDE + x as usize * 4;
    px[at] = px[at].wrapping_add(1);
}

fn tiles_of(changes: &[Change]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = changes.iter().map(|c| (c.col, c.row)).collect();
    out.sort_unstable();
    out
}

/// A film over the whole 4K screen: its check holds kilobytes, not a copy
/// of the screen — after the first frame, after a frame that changed
/// nothing, after one that changed a tile.
#[test]
fn the_check_of_a_4k_region_holds_no_copy_of_it() {
    let rect = Rect::new(0, 0, W4K, H4K);
    let mut px = screen();
    let mut seen = None;
    let first = changed_tiles(&px, STRIDE, rect, &mut seen);
    let grid = (W4K.div_ceil(TILE) * H4K.div_ceil(TILE)) as usize;
    assert_eq!(first.len(), grid, "a new region: every tile of it changed");
    let held = seen.as_ref().expect("the check keeps what the region was").bytes();
    assert!(held <= MOST, "the check of a 4K region holds {held} B, want at most {MOST} B (a hash a tile, not a copy)");

    assert!(changed_tiles(&px, STRIDE, rect, &mut seen).is_empty(), "a 4K region that did not change: no tile to encode");
    let held = seen.as_ref().unwrap().bytes();
    assert!(held <= MOST, "after a frame that changed nothing the check holds {held} B");

    touch(&mut px, 1000, 1000);
    let one = tiles_of(&changed_tiles(&px, STRIDE, rect, &mut seen));
    assert_eq!(one, vec![(1000 / TILE, 1000 / TILE)], "one pixel changed: its tile alone");
    let held = seen.as_ref().unwrap().bytes();
    assert!(held <= MOST, "after a frame that changed a tile the check holds {held} B");
    assert!(changed_tiles(&px, STRIDE, rect, &mut seen).is_empty(), "the changed tile is the check's now: the same frame changes nothing");
}

/// The tiles a frame changed, whatever their place: a corner, the last
/// row of tiles (2160 is not a multiple of 64), several at once; a
/// change undone is a change too.
#[test]
fn the_check_finds_each_changed_tile() {
    let rect = Rect::new(0, 0, W4K, H4K);
    let mut px = screen();
    let mut seen = None;
    changed_tiles(&px, STRIDE, rect, &mut seen);
    touch(&mut px, 0, 0);
    touch(&mut px, W4K - 1, H4K - 1);
    touch(&mut px, 64 * 7 + 63, 64 * 3);
    let got = tiles_of(&changed_tiles(&px, STRIDE, rect, &mut seen));
    let last = (W4K.div_ceil(TILE) - 1, H4K.div_ceil(TILE) - 1);
    assert_eq!(got, vec![(0, 0), (7, 3), last], "three pixels changed in three tiles");
    px[0] = px[0].wrapping_sub(1);
    assert_eq!(tiles_of(&changed_tiles(&px, STRIDE, rect, &mut seen)), vec![(0, 0)], "a pixel put back as it was before: its tile changed again");
}

/// A region off the grid: only its own pixels count — a change beside it
/// in a tile it shares is not the film's; the tiles are of the window's
/// grid. A new rectangle is all new, and its check is small too.
#[test]
fn only_the_regions_pixels_count() {
    let rect = Rect::new(100, 70, 1000, 600);
    let mut px = screen();
    let mut seen = None;
    let first = changed_tiles(&px, STRIDE, rect, &mut seen);
    let cols = (rect.x + rect.w).div_ceil(TILE) - rect.x / TILE;
    let rows = (rect.y + rect.h).div_ceil(TILE) - rect.y / TILE;
    assert_eq!(first.len(), (cols * rows) as usize, "a new region off the grid: every grid tile it reaches");

    touch(&mut px, rect.x - 1, rect.y + 10);
    touch(&mut px, rect.x + 10, rect.y - 1);
    touch(&mut px, rect.x + rect.w, rect.y + rect.h);
    assert!(changed_tiles(&px, STRIDE, rect, &mut seen).is_empty(), "pixels beside the region, in tiles it shares, changed: not the film");
    touch(&mut px, rect.x, rect.y);
    assert_eq!(tiles_of(&changed_tiles(&px, STRIDE, rect, &mut seen)), vec![(rect.x / TILE, rect.y / TILE)], "the region's corner changed");

    let moved = Rect::new(128, 64, 640, 384);
    let all = changed_tiles(&px, STRIDE, moved, &mut seen);
    assert_eq!(all.len(), 10 * 6, "the region moved: every tile of the new rectangle");
    let held = seen.as_ref().unwrap().bytes();
    assert!(held <= MOST, "the check of a moved region holds {held} B");
    assert!(changed_tiles(&px, STRIDE, moved, &mut seen).is_empty(), "the moved region did not change");
}
