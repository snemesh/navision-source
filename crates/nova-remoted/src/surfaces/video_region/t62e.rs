// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T62e: a film that plays on while, once, something beside it moves.
//!
//! Live (pan720 in Chrome, 05-stage0-measure.md): the camera pans over a
//! picture; once in a few seconds the tile encoder finds a `Moved` in the
//! strip of the page beside the region. The region was taken for scrolled
//! (T62c (1)) and, the film changing it at every commit, the detector held
//! it for good: the film went without loss to the end, 1.4 MB a frame. A
//! scroll moves at most commits while it goes on; a lone move stops the
//! region for no longer than [`detect::MIN_HOT`].

use super::*;

/// A window of 16×6 tiles: the film on the left, a page strip beside it.
const WW: u32 = 1024;
const WH: u32 = 384;
/// The strip of the page beside the film (text, every line its own).
const STRIP: Rect = Rect { x: 512, y: 0, w: 512, h: 384 };

/// A pixel of line `y` of the page, column `x` (as in T62c: dark dots on
/// light, every line of its own, so `scroll::guess` finds a move).
fn doc(x: u32, y: u32) -> [u8; 4] {
    let mut h = (u64::from(x / 2) << 32 | u64::from(y)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^= h >> 29;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 32;
    if h % 7 == 0 { [0x20, 0x22, 0x28, 0xff] } else { [0xf4, 0xf2, 0xee, 0xff] }
}

/// The strip of window `id` showing the page scrolled by `off` lines.
fn strip(rig: &mut Rig, id: SurfaceId, off: u32) {
    let win = rig.wins.get_mut(&id).unwrap();
    let width = win.memory.width as usize;
    let px = win.memory.pixels_mut();
    for y in STRIP.y..STRIP.y + STRIP.h {
        for x in STRIP.x..STRIP.x + STRIP.w {
            let i = (y as usize * width + x as usize) * 4;
            px[i..i + 4].copy_from_slice(&doc(x, y + off));
        }
    }
}

fn moves(updates: &[SurfaceUpdate]) -> usize {
    updates.iter().flat_map(|u| &u.tiles).filter(|t| matches!(t, Tile::Moved { .. })).count()
}

#[tokio::test]
async fn a_lone_move_beside_a_film_does_not_stop_its_region() {
    const ID: SurfaceId = SurfaceId(6501);
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.window(ID, WW, WH);
    strip(&mut rig, ID, 0);
    let t0 = rig.t0;
    let whole = Rect::new(0, 0, WW, WH);
    rig.commit(ID, whole, t0).await;
    let (commits, mut last) = rig.film(ID, REGION, t0 + STEP).await;
    assert!(!jpegs(&commits[HOT - 1]).is_empty(), "the harness: the film goes JPEG before the move");

    // One commit: the film's next frame and the strip beside it moved by
    // 16 lines (the window commits all of it, as Chrome does).
    last += STEP;
    strip(&mut rig, ID, 16);
    rig.noise(ID, REGION);
    let shift = rig.commit(ID, whole, last).await;
    assert!(moves(&shift) > 0, "the harness: the strip's move goes as Tile::Moved");

    // The film plays on for a second; the strip stands.
    let mut lossy = Vec::new();
    for k in 0..HOT {
        last += STEP;
        rig.noise(ID, REGION);
        let c = rig.commit(ID, REGION, last).await;
        lossy.push(!jpegs(&c).is_empty());
        assert!(jpegs(&c).iter().all(|(r, _)| within(r, &REGION)), "film commit {k} after the move: JPEG out of the film {REGION:?}: {:?}", jpegs(&c));
    }
    assert!(!lossy[0], "the harness: the move beside the film was taken for a scroll at once (the region went without loss)");
    // Back within MIN_HOT and a commit or two, JPEG to the end.
    let back = (detect::MIN_HOT.as_millis() / STEP.as_millis()) as usize + 2;
    assert!(lossy[back..].iter().all(|&l| l), "a lone move beside the film stopped its region for good: JPEG in film commits {lossy:?}");
}
