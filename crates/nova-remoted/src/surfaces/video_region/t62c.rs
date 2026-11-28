// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T62c: a video region on a page that scrolls, and two
//! windows with video on one channel.
//!
//! (1) A page with a playing film scrolls (the encoder finds `Moved` over
//!     the open region). The detector answers `Lossless` at once, but T62b
//!     lost the answer: every scroll commit went JPEG in the old rectangle,
//!     with the page's text in it, where a cheap `Moved` would do. Now: the
//!     commit that first scrolls may still carry the old JPEG (whether a
//!     commit scrolls is known only once it is encoded), every commit of
//!     the scroll after it has no `Tile::Jpeg`, the old place goes without
//!     loss or by a move, and the client's copy is the window bit for bit.
//!     After the scroll the film plays on at its new place and opens a
//!     region there by its heat, as any film does — not at once.
//! (2) The congestion window is one for the connection: the budget of a
//!     window's frame (`Surfaces::budget`) is shared by the windows whose
//!     region is open (`video.lossy`) — two films on one channel take half
//!     each, one film the whole; a window whose region stood still no
//!     longer takes a share. Seen through the quality too: a budget that
//!     holds one film at the highest quality takes both down when a second
//!     opens.

use super::*;
use crate::video::detect;

/// A tall page: 10×16 tiles, its film 5×3 tiles of it, on the grid.
const PW: u32 = 640;
const PH: u32 = 1024;
/// The film where the page is before the scroll.
const OLD: Rect = Rect { x: 128, y: 512, w: 320, h: 192 };
/// The page goes up by this a commit, for this many commits.
const DY: u32 = 32;
const SCROLLS: u32 = 8;
/// The film where the scroll leaves it: on the grid again.
const NEW: Rect = Rect { x: 128, y: OLD.y - DY * SCROLLS, w: 320, h: 192 };

/// A pixel of line `y` of the page, column `x`: dark dots on a light
/// background, as text (far under the density of a film), every line of
/// its own (so a scroll is found: `scroll::guess` votes on unique lines).
fn doc(x: u32, y: u32) -> [u8; 4] {
    let mut h = (u64::from(x / 2) << 32 | u64::from(y)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^= h >> 29;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 32;
    if h % 7 == 0 { [0x20, 0x22, 0x28, 0xff] } else { [0xf4, 0xf2, 0xee, 0xff] }
}

/// The window `id` showing the page scrolled down by `off` lines.
fn show(rig: &mut Rig, id: SurfaceId, off: u32) {
    let win = rig.wins.get_mut(&id).unwrap();
    let width = win.memory.width;
    for (i, p) in win.memory.pixels_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        p.copy_from_slice(&doc(x, y + off));
    }
}

/// The film's place in the window with the page scrolled by `off`.
fn film_at(off: u32) -> Rect {
    Rect { y: OLD.y - off, ..OLD }
}

fn moves(updates: &[SurfaceUpdate]) -> usize {
    updates.iter().flat_map(|u| &u.tiles).filter(|t| matches!(t, Tile::Moved { .. })).count()
}

/// The JPEG tiles of a commit that touch `rect`.
fn jpegs_over(updates: &[SurfaceUpdate], rect: &Rect) -> Vec<(Rect, u8)> {
    jpegs(updates).into_iter().filter(|(r, _)| crosses(r, rect)).collect()
}

/// T62c (1): a page with a film whose region is open scrolls for 8 commits
/// (32 lines a commit, the film playing on as it goes up with the page).
/// After the first scroll commit none has `Tile::Jpeg`; the scroll goes by
/// moves; the old place is drawn without loss, the client's copy the
/// window bit for bit after each; a debug line names the window and the
/// old rectangle when its region gives way to the scroll. Then the film
/// plays at its new place: no JPEG at once, JPEG within the new rectangle
/// once it is hot again, none in the old one.
#[tokio::test]
async fn a_page_scrolled_over_an_open_region_goes_by_moves() {
    const ID: SurfaceId = SurfaceId(6301);
    let (lines, _guard) = catch();
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.window(ID, PW, PH);
    show(&mut rig, ID, 0);
    let t0 = rig.t0;
    rig.commit(ID, Rect::new(0, 0, PW, PH), t0).await;
    assert!(rig.exact(ID), "the harness: the first commit gives the client the page");
    let (commits, mut last) = rig.film(ID, OLD, t0 + STEP).await;
    let hot = jpegs(&commits[HOT - 1]);
    assert!(!hot.is_empty(), "the harness: the film on the page goes JPEG before the scroll");
    assert!(hot.iter().all(|(r, _)| within(r, &OLD)), "the harness: the film's JPEG is in {OLD:?}: {hot:?}");

    let before = about(&lines, Level::DEBUG, ID).len();
    let mut moved = 0;
    for k in 1..=SCROLLS {
        last += STEP;
        let off = DY * k;
        show(&mut rig, ID, off);
        rig.noise(ID, film_at(off));
        let c = rig.commit(ID, Rect::new(0, 0, PW, PH), last).await;
        moved += usize::from(moves(&c) > 0);
        if k == 1 {
            // Whether it scrolls is known once it is encoded: the old JPEG
            // may go once more.
            continue;
        }
        let old = jpegs_over(&c, &OLD);
        assert!(old.is_empty(), "scroll commit {k} of {SCROLLS}: the page over the old region went as JPEG, not moved: {old:?}");
        let any = jpegs(&c);
        assert!(any.is_empty(), "scroll commit {k}: JPEG while the page scrolls (the film moves every commit): {any:?}");
        assert!(rig.exact(ID), "after scroll commit {k} the client's copy is not the window: the old place did not go without loss");
    }
    assert!(moved * 2 >= SCROLLS as usize, "the harness: the scroll goes by Tile::Moved, yet only {moved} of {SCROLLS} commits moved");
    let said: Vec<String> = about(&lines, Level::DEBUG, ID).split_off(before);
    let old = format!("{OLD:?}");
    assert!(said.iter().any(|l| l.contains(&old)), "debug: the region {OLD:?} of {ID:?} gave way to the scroll; logged meanwhile: {said:?}");

    // The film plays on at its new place.
    let (commits, _) = rig.film(ID, NEW, last + STEP).await;
    for (k, c) in commits.iter().enumerate() {
        let old = jpegs_over(c, &OLD);
        assert!(old.is_empty(), "film commit {k} after the scroll: JPEG in the old place {OLD:?}: {old:?}");
        let tiles = jpegs(c);
        assert!(tiles.iter().all(|(r, _)| within(r, &NEW)), "film commit {k} after the scroll: JPEG out of the film's new place {NEW:?}: {tiles:?}");
    }
    assert!(jpegs(&commits[0]).is_empty() && jpegs(&commits[1]).is_empty(), "the film at its new place went JPEG at once, not by its heat");
    let lossy: Vec<usize> = (0..HOT).filter(|&k| !jpegs(&commits[k]).is_empty()).collect();
    assert!(commits[HOT - 5..].iter().all(|c| !jpegs(c).is_empty()), "the film hot at {NEW:?} after the scroll: JPEG in commits {lossy:?} of {HOT}");
}

/// Both films of [`two_films_share_the_channel`] a commit each, one after
/// the other, `n` times from `from`: the quality of each one's last JPEG.
async fn both(rig: &mut Rig, a: SurfaceId, b: SurfaceId, from: Instant, n: u32) -> (Instant, Option<u8>, Option<u8>) {
    let (mut at, mut qa, mut qb) = (from, None, None);
    for k in 0..n {
        at = from + STEP * k;
        rig.noise(a, REGION);
        qa = jpegs(&rig.commit(a, REGION, at).await).first().map(|&(_, q)| q).or(qa);
        rig.noise(b, REGION);
        qb = jpegs(&rig.commit(b, REGION, at).await).first().map(|&(_, q)| q).or(qb);
    }
    (at, qa, qb)
}

/// T62c (2): the budget of a frame is the channel's for one film and half
/// of it each for two (one channel: its congestion window is the
/// connection's); once the second film stands still, its window takes no
/// share and the first has the whole again. Windows with no region take
/// none: with none open, one window's budget is the whole too.
#[tokio::test]
async fn two_films_share_the_channel() {
    const A: SurfaceId = SurfaceId(6311);
    const B: SurfaceId = SurfaceId(6312);
    let channel = crate::pace::Path { rtt: Duration::from_millis(20), min_rtt: Duration::from_millis(20), cwnd: 2 << 20 };
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.s.path_with(channel);
    rig.window(A, W, H);
    rig.window(B, W, H);
    let t0 = rig.t0;
    rig.commit(A, Rect::new(0, 0, W, H), t0).await;
    rig.commit(B, Rect::new(0, 0, W, H), t0).await;
    let whole = rig.s.budget();
    assert!(whole > 1 && whole < u64::MAX, "the harness: a budget from the tests' channel, {whole} B");

    let (commits, last) = rig.film(A, REGION, t0 + STEP).await;
    assert!(!jpegs(&commits[HOT - 1]).is_empty(), "the harness: A's film goes JPEG");
    let one = rig.s.budget();
    assert_eq!(one, whole, "one film on the channel has its whole budget ({whole} B), got {one} B");

    let (last, _, qb) = both(&mut rig, A, B, last + STEP, HOT as u32).await;
    assert!(qb.is_some(), "the harness: B's film goes JPEG beside A's");
    let two = rig.s.budget();
    assert!(two * 2 <= whole, "two films on one channel: {two} B a frame each, the channel holds {whole} B a frame for all");
    assert!(two > 0, "two films still have some budget");

    // B stands still, A goes on: B's region drawn again without loss.
    let mut at = last;
    for _ in 0..8 {
        at += STEP;
        rig.noise(A, REGION);
        rig.commit(A, REGION, at).await;
    }
    rig.s.tick_at(at + Duration::from_millis(1));
    let mut redrawn = rig.encoded(Duration::from_secs(5)).await.expect("the harness: B's still region drawn again");
    while let Some(more) = rig.encoded(Duration::from_millis(200)).await {
        redrawn.extend(more);
    }
    assert!(rig.exact(B), "the harness: B's region drawn again without loss");
    let back = rig.s.budget();
    assert_eq!(back, whole, "B's film stood still ({:?}): A alone has the whole budget again ({whole} B), got {back} B", detect::STILL);
}

/// T62c (2), seen in the quality: a channel that holds one film at the
/// highest quality (its budget one and a half of the film's JPEG) keeps it
/// there; once a second film opens on the same channel, each has under its
/// JPEG and both go down.
#[tokio::test]
async fn a_second_film_takes_the_quality_down() {
    const A: SurfaceId = SurfaceId(6321);
    const B: SurfaceId = SurfaceId(6322);
    let mut rig = Rig::new(Some(&jpeg_client()));
    rig.window(A, W, H);
    rig.window(B, W, H);
    let t0 = rig.t0;
    rig.commit(A, Rect::new(0, 0, W, H), t0).await;
    rig.commit(B, Rect::new(0, 0, W, H), t0).await;
    let (commits, mut last) = rig.film(A, REGION, t0 + STEP).await;
    let film: Vec<u64> = commits[HOT - 3..]
        .iter()
        .map(|c| c.iter().flat_map(|u| &u.tiles).map(|t| if let Tile::Jpeg { data, .. } = t { data.len() as u64 } else { 0 }).sum())
        .collect();
    assert!(film.iter().all(|&b| b > 0), "the harness: A's film goes JPEG with no channel known");
    assert!(jpegs(&commits[HOT - 1]).iter().all(|&(_, q)| q == jpeg::MAX_QUALITY), "the harness: no channel, the highest quality");
    let frame = *film.iter().max().unwrap();

    let min_rtt = Duration::from_millis(20);
    let frames = u64::from(crate::pace::frames(min_rtt, 0));
    rig.s.path_with(crate::pace::Path { rtt: min_rtt, min_rtt, cwnd: frames * frame * 3 / 2 });
    for k in 0..8 {
        last += STEP;
        rig.noise(A, REGION);
        let q = jpegs(&rig.commit(A, REGION, last).await);
        assert!(q.iter().all(|&(_, q)| q == jpeg::MAX_QUALITY), "the harness: A alone, a budget of 1.5 its JPEG, frame {k}: quality {q:?}");
    }

    // B's film opens beside A's.
    let (last, ..) = both(&mut rig, A, B, last + STEP, HOT as u32).await;
    let (_, qa, qb) = both(&mut rig, A, B, last + STEP, 8).await;
    let (qa, qb) = (qa.expect("the harness: A goes JPEG"), qb.expect("the harness: B goes JPEG"));
    assert!(qa < jpeg::MAX_QUALITY, "two films on a channel that holds one at the highest quality: A still at {qa}");
    assert!(qb < jpeg::MAX_QUALITY, "two films on a channel that holds one at the highest quality: B still at {qb}");
}
