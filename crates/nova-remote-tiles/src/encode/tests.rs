// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The encoder against the client side: whatever the commits, the client's
//! copy ends up as the program's buffer, and only what changed is sent.

use super::*;
use crate::{Canvas, Encoding};

/// A test window: BGRA rows with `pad` bytes after each.
struct Window {
    width: u32,
    height: u32,
    stride: usize,
    px: Vec<u8>,
}

impl Window {
    fn new(width: u32, height: u32, pad: usize) -> Self {
        let stride = width as usize * 4 + pad;
        Self { width, height, stride, px: vec![0; stride * height as usize] }
    }

    fn frame(&self) -> Frame<'_> {
        Frame::new(self.width, self.height, self.stride, false, &self.px).unwrap()
    }

    fn fill(&mut self, r: Rect, mut f: impl FnMut(u32, u32) -> [u8; 4]) {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let i = y as usize * self.stride + x as usize * 4;
                self.px[i..i + 4].copy_from_slice(&f(x, y));
            }
        }
    }

    /// What the client should show: rows without padding.
    fn rows(&self) -> Vec<u8> {
        (0..self.height as usize).flat_map(|y| self.px[y * self.stride..y * self.stride + self.width as usize * 4].to_vec()).collect()
    }

    /// Lines of "text" that differ per line `n`: a terminal's content.
    fn text(&mut self, top: u32, lines: std::ops::Range<u32>) {
        for (i, n) in lines.enumerate() {
            let y0 = top + i as u32 * 16;
            if y0 + 16 > self.height {
                break;
            }
            self.fill(Rect::new(0, y0, self.width, 16), |x, y| {
                let cell = (x / 8).wrapping_mul(0x9e37_79b9) ^ n.wrapping_mul(0x85eb_ca6b) ^ (y - y0).wrapping_mul(0xc2b2_ae35);
                let ink = (x / 8 + n * 7) % 5 != 0 && cell.rotate_left(x % 8) % 7 < 3;
                if ink { [220, 220, 220, 255] } else { [30, 30, 30, 255] }
            });
        }
    }
}

fn send(enc: &mut Encoder, canvas: &mut Canvas, win: &Window, damage: &[Rect]) -> Stats {
    let commit = enc.encode(&win.frame(), damage).unwrap();
    let stats = commit.stats;
    let updates = commit.updates(SurfaceId(1), 1);
    assert!(updates.last().unwrap().done && updates.iter().rev().skip(1).all(|u| !u.done));
    for tile in updates.iter().flat_map(|u| &u.tiles) {
        canvas.apply(tile).unwrap();
    }
    assert!(canvas.pixels == win.rows(), "the client's copy differs from the window after {stats:?}");
    stats
}

#[test]
fn the_first_commit_goes_whole_and_an_unchanged_one_sends_nothing() {
    let mut win = Window::new(200, 130, 12);
    win.text(0, 0..8);
    let mut enc = Encoder::new(Config::default());
    let mut canvas = Canvas::new(200, 130);
    let first = send(&mut enc, &mut canvas, &win, &[]);
    assert_eq!(first.changed, 4 * 3, "every tile, whatever the damage");
    let again = send(&mut enc, &mut canvas, &win, &[Rect::new(0, 0, 200, 130)]);
    assert_eq!((again.damaged, again.changed, again.bytes), (12, 0, 0), "a whole redraw of the same pixels");
    let none = enc.encode(&win.frame(), &[]).unwrap();
    assert_eq!(none.updates(SurfaceId(1), 2).len(), 1, "still one update the client presents");
}

#[test]
fn a_blinking_cursor_costs_one_tile() {
    let mut win = Window::new(640, 480, 0);
    win.text(0, 0..30);
    let mut enc = Encoder::new(Config::default());
    let mut canvas = Canvas::new(640, 480);
    send(&mut enc, &mut canvas, &win, &[]);
    win.fill(Rect::new(70, 100, 8, 16), |_, _| [255, 255, 255, 255]);
    // The program says it redrew everything.
    let stats = send(&mut enc, &mut canvas, &win, &[Rect::new(0, 0, 640, 480)]);
    assert_eq!(stats.changed, 1);
    assert!(stats.bytes < 2000, "{stats:?}");
}

#[test]
fn scrolling_sends_a_move_and_the_new_lines() {
    let mut win = Window::new(1280, 800, 0);
    win.text(0, 0..50);
    let mut enc = Encoder::new(Config::default());
    let mut canvas = Canvas::new(1280, 800);
    let full = send(&mut enc, &mut canvas, &win, &[]);
    // Three lines up: the terminal redraws and damages everything.
    win.text(0, 3..53);
    let stats = send(&mut enc, &mut canvas, &win, &[Rect::new(0, 0, 1280, 800)]);
    assert_eq!(stats.moved, Some(-48));
    assert_eq!(stats.changed, 40, "only the two bottom rows of tiles: {stats:?}");
    assert!(stats.bytes * 5 < full.bytes, "scrolled {} vs whole {}", stats.bytes, full.bytes);
    // And down again, by a number of rows that is no multiple of a tile.
    win.text(0, 0..50);
    let stats = send(&mut enc, &mut canvas, &win, &[Rect::new(0, 0, 1280, 800)]);
    assert_eq!(stats.moved, Some(48));
}

#[test]
fn scattered_damage_is_no_scroll_and_still_right() {
    let mut win = Window::new(300, 300, 4);
    win.text(0, 0..18);
    let mut enc = Encoder::new(Config::default());
    let mut canvas = Canvas::new(300, 300);
    send(&mut enc, &mut canvas, &win, &[]);
    win.fill(Rect::new(0, 0, 10, 10), |_, _| [1, 2, 3, 255]);
    win.fill(Rect::new(290, 290, 10, 10), |x, y| [x as u8, y as u8, 0, 255]);
    let stats = send(&mut enc, &mut canvas, &win, &[Rect::new(0, 0, 10, 10), Rect::new(290, 290, 10, 10)]);
    assert_eq!((stats.damaged, stats.changed, stats.moved), (2, 2, None));
}

#[test]
fn one_colour_goes_as_solid_rectangles() {
    let mut win = Window::new(400, 100, 0);
    win.fill(Rect::new(0, 0, 400, 100), |_, _| [240, 240, 240, 255]);
    let mut enc = Encoder::new(Config::default());
    let commit = enc.encode(&win.frame(), &[]).unwrap();
    let tiles: Vec<_> = commit.batches.concat();
    assert_eq!(tiles.len(), 2, "one rectangle per row of tiles: {tiles:?}");
    assert!(tiles.iter().all(|t| matches!(t, Tile::Solid { color: [240, 240, 240, 255], .. })));
    assert_eq!(tiles[0].rect(), Rect::new(0, 0, 400, 64));
}

#[test]
fn a_new_size_or_a_forgotten_copy_goes_whole() {
    let mut win = Window::new(100, 100, 0);
    win.text(0, 0..6);
    let mut enc = Encoder::new(Config::default());
    let mut canvas = Canvas::new(100, 100);
    send(&mut enc, &mut canvas, &win, &[]);
    enc.forget();
    let mut canvas = Canvas::new(100, 100);
    assert_eq!(send(&mut enc, &mut canvas, &win, &[]).changed, 4);
    // Same tile grid, different width: still whole.
    let mut wider = Window::new(110, 100, 0);
    wider.text(0, 0..6);
    let mut canvas = Canvas::new(110, 100);
    assert_eq!(send(&mut enc, &mut canvas, &wider, &[Rect::new(0, 0, 1, 1)]).changed, 4);
}

#[test]
fn random_commits_always_converge() {
    let mut seed = 0x2545_f491_u64;
    let mut rand = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % u64::from(n.max(1))) as u32
    };
    for codec in [Codec::Zstd { level: 1 }, Codec::Lz4, Codec::Raw] {
        for threads in [1, 3] {
            let config = Config { codec, scroll: true, threads: NonZeroUsize::new(threads).unwrap() };
            let (w, h) = (100 + rand(300), 100 + rand(300));
            let mut win = Window::new(w, h, rand(3) as usize * 4);
            win.text(0, 0..h / 16);
            let mut enc = Encoder::new(config);
            let mut canvas = Canvas::new(w, h);
            send(&mut enc, &mut canvas, &win, &[]);
            for step in 0..40 {
                let mut damage = Vec::new();
                match rand(4) {
                    0 => {
                        let shift = 1 + rand(5);
                        win.text(0, step + shift..step + shift + h / 16);
                        damage.push(Rect::new(0, 0, w, h));
                    }
                    _ => {
                        for _ in 0..1 + rand(3) {
                            let r = Rect::new(rand(w), rand(h), 1 + rand(80), 1 + rand(80));
                            let r = Rect::new(r.x, r.y, r.w.min(w - r.x), r.h.min(h - r.y));
                            let v = rand(255) as u8;
                            win.fill(r, |x, _| [v, x as u8, 9, 255]);
                            damage.push(r);
                        }
                    }
                }
                send(&mut enc, &mut canvas, &win, &damage);
            }
        }
    }
}

#[test]
fn a_huge_commit_is_cut_into_batches() {
    let mut win = Window::new(2048, 2048, 0);
    let mut x = 1_u32;
    win.fill(Rect::new(0, 0, 2048, 2048), |_, _| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x.to_le_bytes()
    });
    let mut enc = Encoder::new(Config::default());
    let commit = enc.encode(&win.frame(), &[]).unwrap();
    assert!(commit.batches.len() >= 4, "16 MiB of noise in batches of 4 MiB");
    for batch in &commit.batches {
        let bytes: usize = batch.iter().map(|t| if let Tile::Pixels { data, .. } = t { data.len() } else { 0 }).sum();
        assert!(bytes <= BATCH_BYTES);
        assert!(batch.iter().all(|t| matches!(t, Tile::Pixels { encoding: Encoding::Raw, .. })));
    }
}

// Scrolling beyond one rectangle and one axis (T5): a window of two panes
// where the program damages each pane on its own, and sideways scrolling.

/// The test windows below: a sidebar of four tiles and a pane of sixteen.
const SIDE: u32 = 256;
const PANES: [Rect; 2] = [Rect { x: 0, y: 0, w: SIDE, h: 640 }, Rect { x: SIDE, y: 0, w: 1280 - SIDE, h: 640 }];

impl Window {
    /// Lines of "text" as [`Window::text`] draws them, in columns `cols` only.
    fn text_in(&mut self, cols: std::ops::Range<u32>, top: u32, lines: std::ops::Range<u32>) {
        for (i, n) in lines.enumerate() {
            let y0 = top + i as u32 * 16;
            if y0 + 16 > self.height {
                break;
            }
            self.fill(Rect::new(cols.start, y0, cols.len() as u32, 16), |x, y| {
                let cell = (x / 8).wrapping_mul(0x9e37_79b9) ^ n.wrapping_mul(0x85eb_ca6b) ^ (y - y0).wrapping_mul(0xc2b2_ae35);
                let ink = (x / 8 + n * 7) % 5 != 0 && cell.rotate_left(x % 8) % 7 < 3;
                if ink { [220, 220, 220, 255] } else { [30, 30, 30, 255] }
            });
        }
    }

    /// A wide picture seen from its column `left`: every pixel its own,
    /// so that every column and every row of it is unlike the others.
    fn picture(&mut self, left: u32) {
        self.fill(Rect::new(0, 0, self.width, self.height), |x, y| mix(x + left, y));
    }

    /// Noise of its own for `seed`, in `r`: what a video shows.
    fn noise(&mut self, r: Rect, seed: u32) {
        self.fill(r, |x, y| mix(x ^ seed.wrapping_mul(0x27d4_eb2d), y.wrapping_add(seed.wrapping_mul(0x1656_67b1))));
    }
}

fn mix(x: u32, y: u32) -> [u8; 4] {
    let v = x.wrapping_mul(0x9e37_79b9) ^ y.wrapping_mul(0x85eb_ca6b);
    let v = (v ^ (v >> 15)).wrapping_mul(0x2c1b_3c6d);
    let v = v ^ (v >> 12);
    [v as u8, (v >> 8) as u8, (v >> 16) as u8, 255]
}

/// A move a commit carried: where the rows land, and where they come from.
type Moved = (Rect, (u32, u32));

/// [`send`], also giving the moves the commit carried.
fn send_moves(enc: &mut Encoder, canvas: &mut Canvas, win: &Window, damage: &[Rect]) -> (Stats, Vec<Moved>) {
    let commit = enc.encode(&win.frame(), damage).unwrap();
    let stats = commit.stats;
    let mut moves: Vec<_> = commit
        .batches
        .iter()
        .flatten()
        .filter_map(|t| if let Tile::Moved { rect, from } = t { Some((*rect, *from)) } else { None })
        .collect();
    moves.sort_by_key(|(rect, _)| (rect.x, rect.y));
    for tile in commit.updates(SurfaceId(1), 1).iter().flat_map(|u| &u.tiles) {
        canvas.apply(tile).unwrap();
    }
    assert!(canvas.pixels == win.rows(), "the client's copy differs from the window after {stats:?}, moves {moves:?}");
    (stats, moves)
}

/// An encoder that looks for scrolling and one that does not, with their
/// clients, fed the same commits: what the move saves.
struct Twin {
    on: (Encoder, Canvas),
    off: (Encoder, Canvas),
}

impl Twin {
    fn new(win: &Window) -> Self {
        let mut twin = Self {
            on: (Encoder::new(Config::default()), Canvas::new(win.width, win.height)),
            off: (Encoder::new(Config { scroll: false, ..Config::default() }), Canvas::new(win.width, win.height)),
        };
        twin.send(win, &[]);
        twin
    }

    /// The commit with scrolling looked for, its moves, and the bytes it
    /// would have cost without.
    fn send(&mut self, win: &Window, damage: &[Rect]) -> (Stats, Vec<Moved>, u64) {
        let (stats, moves) = send_moves(&mut self.on.0, &mut self.on.1, win, damage);
        let plain = send(&mut self.off.0, &mut self.off.1, win, damage);
        (stats, moves, plain.bytes)
    }
}

#[test]
fn two_panes_one_scrolled_moves() {
    let mut win = Window::new(1280, 640, 0);
    win.text_in(0..SIDE, 0, 500..540);
    win.text_in(SIDE..1280, 0, 0..40);
    let mut twin = Twin::new(&win);
    // The pane scrolls three lines up; the program damages both panes,
    // the sidebar redrawn as it was.
    win.text_in(SIDE..1280, 0, 3..43);
    let (stats, moves, plain) = twin.send(&win, &PANES);
    assert_eq!(moves, [(Rect::new(SIDE, 0, 1280 - SIDE, 640 - 48), (SIDE, 48))], "the pane's rows, not the sidebar's: {stats:?}");
    assert_eq!(stats.changed, 16, "only the bottom row of the pane's tiles: {stats:?}");
    assert!(stats.bytes * 4 < plain, "scrolled {} vs without a move {plain}", stats.bytes);
    // And back down.
    win.text_in(SIDE..1280, 0, 0..40);
    let (stats, moves, plain) = twin.send(&win, &PANES);
    assert_eq!(moves, [(Rect::new(SIDE, 48, 1280 - SIDE, 640 - 48), (SIDE, 0))], "{stats:?}");
    assert_eq!(stats.changed, 16, "only the top row of the pane's tiles: {stats:?}");
    assert!(stats.bytes * 4 < plain, "scrolled {} vs without a move {plain}", stats.bytes);
}

#[test]
fn two_panes_scrolled_apart_move_each() {
    let mut win = Window::new(1280, 640, 0);
    win.text_in(0..SIDE, 0, 500..540);
    win.text_in(SIDE..1280, 0, 3..43);
    let mut twin = Twin::new(&win);
    // The sidebar two lines up, the pane three lines down, in one commit.
    win.text_in(0..SIDE, 0, 502..542);
    win.text_in(SIDE..1280, 0, 0..40);
    let (stats, moves, plain) = twin.send(&win, &PANES);
    assert_eq!(
        moves,
        [(Rect::new(0, 0, SIDE, 640 - 32), (0, 32)), (Rect::new(SIDE, 48, 1280 - SIDE, 640 - 48), (SIDE, 0))],
        "a move per pane: {stats:?}"
    );
    assert_eq!(stats.changed, 4 + 16, "the sidebar's bottom row of tiles and the pane's top row: {stats:?}");
    assert!(stats.bytes * 4 < plain, "scrolled {} vs without a move {plain}", stats.bytes);
}

#[test]
fn sideways_scroll_moves() {
    let mut win = Window::new(1280, 640, 0);
    win.picture(0);
    let mut twin = Twin::new(&win);
    let whole = [Rect::new(0, 0, 1280, 640)];
    // The view goes 40 px right: the content moves 40 px left.
    win.picture(40);
    let (stats, moves, plain) = twin.send(&win, &whole);
    assert_eq!(moves.len(), 1, "one sideways move: {stats:?}, {moves:?}");
    let (rect, from) = moves[0];
    assert_eq!((i64::from(from.0) - i64::from(rect.x), i64::from(from.1) - i64::from(rect.y)), (40, 0), "{moves:?}");
    assert_eq!(stats.changed, 10, "only the right column of tiles: {stats:?}");
    assert!(stats.bytes * 4 < plain, "scrolled {} vs without a move {plain}", stats.bytes);
    // And 24 px back left, no multiple of anything: the content moves right.
    win.picture(16);
    let (stats, moves, plain) = twin.send(&win, &whole);
    assert_eq!(moves.len(), 1, "one sideways move: {stats:?}, {moves:?}");
    let (rect, from) = moves[0];
    assert_eq!((i64::from(from.0) - i64::from(rect.x), i64::from(from.1) - i64::from(rect.y)), (-24, 0), "{moves:?}");
    assert_eq!(stats.changed, 10, "only the left column of tiles: {stats:?}");
    assert!(stats.bytes * 4 < plain, "scrolled {} vs without a move {plain}", stats.bytes);
}

#[test]
fn noise_is_not_a_move() {
    let mut win = Window::new(1280, 640, 0);
    win.text(0, 0..40);
    let mut enc = Encoder::new(Config::default());
    let mut canvas = Canvas::new(1280, 640);
    send(&mut enc, &mut canvas, &win, &[]);
    // A video over the whole window, frame after frame.
    for seed in 1..4 {
        win.noise(Rect::new(0, 0, 1280, 640), seed);
        let (stats, moves) = send_moves(&mut enc, &mut canvas, &win, &[Rect::new(0, 0, 1280, 640)]);
        assert_eq!(moves, [], "frame {seed}: {stats:?}");
        assert_eq!(stats.changed, 20 * 10, "frame {seed}: every tile is new");
    }
    // And in one pane of two, the panes damaged apart.
    win.text_in(0..SIDE, 0, 500..540);
    send(&mut enc, &mut canvas, &win, &PANES);
    for seed in 4..7 {
        win.noise(PANES[1], seed);
        let (stats, moves) = send_moves(&mut enc, &mut canvas, &win, &PANES);
        assert_eq!(moves, [], "frame {seed}: {stats:?}");
        assert_eq!(stats.changed, 16 * 10, "frame {seed}: every tile of the pane is new");
    }
}

#[test]
fn fifteen_lines_are_no_move_sixteen_are() {
    // A pane of plain background with `lines` rows of their own: plain
    // rows match anywhere and do not vote, so only those rows do.
    let window = |lines: u32, top: u32| {
        let mut win = Window::new(1280, 640, 0);
        win.text_in(0..SIDE, 0, 500..540);
        win.fill(PANES[1], |_, _| [30, 30, 30, 255]);
        for i in 0..lines {
            win.fill(Rect::new(SIDE, top + i, 1280 - SIDE, 1), |x, _| mix(x, 7000 + i));
        }
        win
    };
    for (lines, moves) in [(15, vec![]), (16, vec![(Rect::new(SIDE, 20, 1280 - SIDE, 620), (SIDE, 0))])] {
        let mut enc = Encoder::new(Config::default());
        let mut canvas = Canvas::new(1280, 640);
        send(&mut enc, &mut canvas, &window(lines, 200), &[]);
        // The rows go 20 down, within one row of tiles.
        let (stats, found) = send_moves(&mut enc, &mut canvas, &window(lines, 220), &PANES);
        assert_eq!(found, moves, "{lines} rows: {stats:?}");
        let changed = if moves.is_empty() { 16 } else { 0 };
        assert_eq!(stats.changed, changed, "{lines} rows: {stats:?}");
    }
}

// ---- T62: a JPEG tile counts its bytes in a batch ----

/// A batch holds at most `BATCH_BYTES` of tile bytes. A `Tile::Jpeg` (a
/// video region, T62) carries its bytes as a `Pixels` does, so it counts
/// by them, not as the 32 bytes of a `Solid` or a `Moved`: two JPEGs of
/// over half a batch each go in two batches, or one update is over the
/// limit the wire allows.
#[test]
fn jpeg_tiles_are_batched_by_their_bytes() {
    let big = BATCH_BYTES / 2 + 1024;
    let jpeg = |x: u32| Tile::Jpeg { rect: Rect::new(x, 0, 64, 64), quality: 80, data: vec![0xa5; big] };
    let batches = batch(vec![jpeg(0), jpeg(64)]);
    assert_eq!(batches.len(), 2, "two JPEGs of {big} bytes each, over {BATCH_BYTES} together: two batches");

    // Beside lossless pixels: their bytes and the JPEG's add up.
    let pixels = Tile::Pixels { rect: Rect::new(128, 0, 64, 64), encoding: Encoding::Raw, data: vec![0; big] };
    assert_eq!(batch(vec![pixels, jpeg(0)]).len(), 2, "pixels and a JPEG of over half a batch each: two batches");

    // Small JPEGs still share one batch.
    let small = (0..8).map(|i| Tile::Jpeg { rect: Rect::new(i * 64, 0, 64, 64), quality: 80, data: vec![1; 4096] }).collect();
    assert_eq!(batch(small).len(), 1, "eight JPEGs of 4 KB: one batch");
}
