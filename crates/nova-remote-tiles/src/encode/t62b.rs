// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T62b: `Encoder::forget_rect` — the client's copy of a
//! rectangle (a video region it got as JPEG) is no longer what the hashes
//! say, and only that rectangle goes again: a still region of a
//! big window costs the region, not the window.
//!
//! The contract: after `forget_rect(rect)` every tile `rect` reaches is
//! sent by the next commit whose damage reaches it, whatever its pixels;
//! no other tile goes for it. The forgetting lasts until the tile is sent
//! (a commit damaged elsewhere does not use it up). A rectangle partly or
//! wholly outside the buffer, or empty, is clipped: no panic.

use super::*;
use crate::Canvas;

const W: u32 = 640;
const H: u32 = 384;
/// The region: 5×3 tiles on the grid.
const REGION: Rect = Rect { x: 128, y: 64, w: 320, h: 192 };

/// An opaque window of noise: every tile goes as pixels, none as solid.
struct Window {
    px: Vec<u8>,
}

impl Window {
    fn new() -> Self {
        let mut x: u32 = 0x9e37_79b9;
        let px = (0..W * H)
            .flat_map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                [x as u8, (x >> 8) as u8, (x >> 16) as u8, 255]
            })
            .collect();
        Self { px }
    }

    fn frame(&self) -> Frame<'_> {
        Frame::new(W, H, W as usize * 4, true, &self.px).unwrap()
    }
}

/// The client's copy after the first, whole commit: the window.
fn start(win: &Window) -> (Encoder, Canvas) {
    let mut enc = Encoder::new(Config::default());
    let mut canvas = Canvas::new(W, H);
    apply(&mut canvas, enc.encode(&win.frame(), &[]).unwrap());
    assert!(canvas.pixels == win.px, "the harness: the first commit gives the client the window");
    (enc, canvas)
}

fn apply(canvas: &mut Canvas, commit: Commit) -> Vec<Tile> {
    let tiles: Vec<Tile> = commit.batches.concat();
    for tile in &tiles {
        canvas.apply(tile).unwrap();
    }
    tiles
}

/// What a JPEG leaves on the client: the pixels of `rect` not the window's.
fn spoil(canvas: &mut Canvas, rect: Rect) {
    for y in rect.y..rect.y + rect.h {
        for x in rect.x..rect.x + rect.w {
            let i = (y * W + x) as usize * 4;
            canvas.pixels[i] ^= 0x15;
        }
    }
}

fn within(a: &Rect, b: &Rect) -> bool {
    a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h
}

/// Acceptance T62b (1): the client got the region as JPEG; after
/// `forget_rect(region)` a commit that damaged the whole window but changed
/// no pixel sends the region's 15 tiles and nothing else, and the client's
/// copy is the window again, bit for bit.
#[test]
fn forget_rect_sends_the_rect_again_and_nothing_else() {
    let win = Window::new();
    let (mut enc, mut canvas) = start(&win);
    spoil(&mut canvas, REGION);
    enc.forget_rect(REGION);
    let commit = enc.encode(&win.frame(), &[Rect::new(0, 0, W, H)]).unwrap();
    let stats = commit.stats;
    let tiles = apply(&mut canvas, commit);
    assert_eq!(stats.changed, 15, "forget_rect of 5×3 tiles: the commit sends them again, {stats:?}");
    for tile in &tiles {
        assert!(within(&tile.rect(), &REGION), "a tile {:?} outside the forgotten {REGION:?} went again", tile.rect());
    }
    assert!(stats.bytes <= REGION.area() * 4 * 2, "the bytes are the region's ({} B), not the window's", stats.bytes);
    assert!(canvas.pixels == win.px, "after the region went again the client's copy is the window, bit for bit");
}

/// A rectangle off the grid forgets every tile it reaches: 100..300 ×
/// 50..150 reaches tiles 1..5 × 0..3, twelve of them.
#[test]
fn forget_rect_reaches_every_tile_it_touches() {
    let win = Window::new();
    let (mut enc, mut canvas) = start(&win);
    let rect = Rect::new(100, 50, 200, 100);
    let reached = Rect::new(64, 0, 256, 192);
    spoil(&mut canvas, rect);
    enc.forget_rect(rect);
    let commit = enc.encode(&win.frame(), &[Rect::new(0, 0, W, H)]).unwrap();
    let stats = commit.stats;
    let tiles = apply(&mut canvas, commit);
    assert_eq!(stats.changed, 12, "{rect:?} reaches 4×3 tiles: {stats:?}");
    assert!(tiles.iter().all(|t| within(&t.rect(), &reached)), "only the tiles {rect:?} reaches go: {:?}", tiles.iter().map(Tile::rect).collect::<Vec<_>>());
    assert!(canvas.pixels == win.px, "the client's copy is the window again");
}

/// The forgetting waits for a commit damaged there: one damaged elsewhere
/// sends nothing of it (nothing changed), the next one damaged over the
/// region sends the region.
#[test]
fn forget_rect_lasts_until_the_tiles_go() {
    let win = Window::new();
    let (mut enc, mut canvas) = start(&win);
    spoil(&mut canvas, REGION);
    enc.forget_rect(REGION);
    let elsewhere = enc.encode(&win.frame(), &[Rect::new(0, 320, 64, 64)]).unwrap();
    assert_eq!(elsewhere.stats.changed, 0, "a commit damaged away from the region sends nothing: {:?}", elsewhere.stats);
    let commit = enc.encode(&win.frame(), &[REGION]).unwrap();
    assert_eq!(commit.stats.changed, 15, "the forgotten tiles still go with the next commit damaged over them: {:?}", commit.stats);
    apply(&mut canvas, commit);
    assert!(canvas.pixels == win.px, "the client's copy is the window again");
    let after = enc.encode(&win.frame(), &[REGION]).unwrap();
    assert_eq!(after.stats.changed, 0, "once sent, the tiles are the client's again: {:?}", after.stats);
}

/// Rectangles partly or wholly outside the buffer, empty ones, and one
/// before the client has anything: clipped, no panic, the copy right.
#[test]
fn forget_rect_clips_and_never_panics() {
    let win = Window::new();
    let mut fresh = Encoder::new(Config::default());
    fresh.forget_rect(REGION);
    let first = fresh.encode(&win.frame(), &[]).unwrap();
    assert_eq!(first.stats.changed, 60, "the first commit still goes whole after a forget_rect: {:?}", first.stats);

    let (mut enc, mut canvas) = start(&win);
    for rect in [Rect::new(10, 10, 0, 0), Rect::new(u32::MAX - 10, 0, 100, 100), Rect::new(0, u32::MAX, u32::MAX, u32::MAX), Rect::new(W, H, 64, 64)] {
        enc.forget_rect(rect);
    }
    let none = enc.encode(&win.frame(), &[Rect::new(0, 0, W, H)]).unwrap();
    assert_eq!(none.stats.changed, 0, "rectangles with no tile of the buffer forget nothing: {:?}", none.stats);
    // The bottom right corner tile only: 576..640 × 320..384.
    spoil(&mut canvas, Rect::new(600, 350, 40, 34));
    enc.forget_rect(Rect::new(600, 350, 500, 500));
    let corner = enc.encode(&win.frame(), &[Rect::new(0, 0, W, H)]).unwrap();
    assert_eq!(corner.stats.changed, 1, "a rectangle past the corner forgets the corner tile: {:?}", corner.stats);
    apply(&mut canvas, corner);
    assert!(canvas.pixels == win.px, "the client's copy is the window again");
}
