// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Finds a video region in a pixel window from what the tile encoder made
//! of its commits, cautiously (the lesson of SPICE: an interface is never
//! taken for a film).
//!
//! A tile is hot when it changed densely (at least [`MIN_BYTES_PER_PIXEL`]
//! after zstd) in at least half of the film commits of the last
//! [`MIN_HOT`], warm when it changed at all in at least half of them. A
//! commit's frame grows from the largest connected group of its changed
//! hot tiles, at least [`MIN_AREA`] pixels, through its changed warm tiles
//! connected to it: a film's flat parts (a gradient, a still background)
//! barely change in bytes, yet change at every frame (T62g). Frames that come
//! at least [`MIN_RATE`] times a second for [`MIN_HOT`], each within a tile
//! of the frame the count began with, open a region. The time the window
//! could not draw (the pace held it, [`Detector::held`]) is not a gap: on a
//! slow path a film of 30 frames a second gets through at 8 (T62h). A commit that is not
//! filmlike (a dark scene, a cursor) does not start the count over; a
//! `Moved` (scrolling) does. Once open, a `Moved` over the region sends it
//! without loss at once; another frame held for [`MIN_HOT`] moves it; it
//! goes lossless after [`STILL`] without a change and is closed after
//! [`CLOSE`].
//!
//! The detector is pure: the time of each commit comes from the caller, it
//! looks at no clock and no pixels.

use nova_remote_protocol::surface::Rect;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

/// The side of a tile of the grid, in pixels.
pub const TILE: u32 = 64;
/// Commits a second that make a rectangle hot.
pub const MIN_RATE: u32 = 10;
/// How long a rectangle must stay hot to be a region; also the window
/// over which the heat of a tile is counted.
pub const MIN_HOT: Duration = Duration::from_millis(500);
/// The least area of a region (256×144: the product, not each side).
pub const MIN_AREA: u64 = 256 * 144;
/// The least size of a film's changed tile after zstd, per pixel.
pub const MIN_BYTES_PER_PIXEL: f64 = 0.6;
/// A region without a change this long is sent without loss.
pub const STILL: Duration = Duration::from_millis(150);
/// A region without a change this long is closed.
pub const CLOSE: Duration = Duration::from_secs(3);

/// A tile of the grid: (column, row).
type Cell = (u32, u32);

/// A tile a commit changed: its place on the grid and its bytes after zstd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub col: u32,
    pub row: u32,
    pub bytes: u32,
}

/// The window's video region after a commit or a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    None,
    /// The region's tiles go as JPEG.
    Lossy(Rect),
    /// The region stood still: its tiles go without loss.
    Lossless(Rect),
}

/// A frame hot so far: each frame since `since` within a tile of `rect`
/// (the frame the count began with), no gap longer than `1 s / MIN_RATE`
/// but for `held`, the time since `last` the window could not draw.
struct Hot {
    rect: Rect,
    since: Instant,
    last: Instant,
    held: Duration,
}

/// An open region and when a commit last changed it.
struct Open {
    rect: Rect,
    changed: Instant,
}

/// The detector of one pixel window (a new one for a new size).
pub struct Detector {
    width: u32,
    height: u32,
    /// The dense tiles and the tiles changed at all of each film commit
    /// of the last [`MIN_HOT`].
    heat: VecDeque<(Instant, Vec<Cell>, Vec<Cell>)>,
    hot: Option<Hot>,
    open: Option<Open>,
}

impl Detector {
    /// A window of `width`×`height` buffer pixels.
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, heat: VecDeque::new(), hot: None, open: None }
    }

    /// A commit at `at` changed `changed`; `moved` — the encoder found
    /// scrolling (`Tile::Moved`) in it.
    pub fn commit(&mut self, at: Instant, changed: &[Change], moved: bool) -> Region {
        self.tick(at);
        let frame = if moved {
            self.hot = None;
            None
        } else {
            self.frame(at, changed)
        };
        if let Some(rect) = frame {
            let gap = Duration::from_secs(1) / MIN_RATE;
            match &mut self.hot {
                Some(hot) if near(&hot.rect, &rect) && at.saturating_duration_since(hot.last).saturating_sub(hot.held) <= gap => {
                    (hot.last, hot.held) = (at, Duration::ZERO);
                }
                _ => self.hot = Some(Hot { rect, since: at, last: at, held: Duration::ZERO }),
            }
        }
        let ready = frame.filter(|_| self.hot.as_ref().is_some_and(|h| at.saturating_duration_since(h.since) >= MIN_HOT));
        let Some(region) = self.open.as_ref().map(|o| o.rect) else {
            if let Some(rect) = ready {
                self.hot = None;
                self.open = Some(Open { rect, changed: at });
                return Region::Lossy(rect);
            }
            return Region::None;
        };
        let inside: Vec<&Change> = changed.iter().filter(|c| overlaps(&self.tile(c), &region)).collect();
        if moved && !inside.is_empty() {
            return Region::Lossless(region);
        }
        // A frame within the region is the film too: a scene that changes
        // only a band of it does not shrink the region (T62g).
        if let Some(rect) = ready.filter(|r| !near(r, &region) && !within(r, &region)) {
            self.hot = None;
            self.open = Some(Open { rect, changed: at });
            return Region::Lossy(rect);
        }
        // The film changes the region: a dense tile in it, or a change of
        // half of it at least (a dark scene); a button on the page left in
        // its place does not.
        let area: u64 = inside.iter().map(|c| self.tile(c).area()).sum();
        if inside.iter().any(|c| self.dense(c)) || area * 2 >= region.area() {
            self.open = Some(Open { rect: region, changed: at });
        }
        self.tick(at)
    }

    /// Whether a commit that changed `changed` and moved `moved` (the
    /// places of its `Tile::Moved`) scrolls: its moves take at least the
    /// area of its dense tiles. A film's own motion (a camera panning) can
    /// be found as a move too, but most of the film still changes densely
    /// around it (T62e); a page scrolling, a film on it or not, moves more
    /// than it changes.
    pub fn scrolls(&self, changed: &[Change], moved: &[Rect]) -> bool {
        let moves: u64 = moved.iter().map(Rect::area).sum();
        let dense: u64 = changed.iter().filter(|c| self.dense(c)).map(|c| self.tile(c).area()).sum();
        moves > 0 && moves >= dense
    }

    /// The window could not draw from `from` to `to` (the pace gave its
    /// frame callback no `Allow`): the program's frames of that time were
    /// never made, so it is no gap between the frames of a film (T62h).
    pub fn held(&mut self, from: Instant, to: Instant) {
        if let Some(hot) = &mut self.hot {
            hot.held += to.saturating_duration_since(from.max(hot.last));
        }
    }

    /// Time went to `at` without a commit.
    pub fn tick(&mut self, at: Instant) -> Region {
        let Some(open) = &self.open else {
            return Region::None;
        };
        let still = at.saturating_duration_since(open.changed);
        if still >= CLOSE {
            self.open = None;
            Region::None
        } else if still >= STILL {
            Region::Lossless(open.rect)
        } else {
            Region::Lossy(open.rect)
        }
    }

    /// When a commit last changed the open region: [`STILL`] after it the
    /// region goes without loss.
    pub fn changed(&self) -> Option<Instant> {
        self.open.as_ref().map(|o| o.changed)
    }

    /// Counts the tiles of a commit into the heat; the box of the largest
    /// connected group of its changed hot tiles, if large enough, grown
    /// through its changed warm tiles connected to it.
    fn frame(&mut self, at: Instant, changed: &[Change]) -> Option<Rect> {
        let dense: Vec<(u32, u32)> = changed.iter().filter(|c| self.dense(c)).map(|c| (c.col, c.row)).collect();
        if dense.is_empty() {
            return None;
        }
        while self.heat.front().is_some_and(|(t, _, _)| at.saturating_duration_since(*t) > MIN_HOT) {
            self.heat.pop_front();
        }
        // Any bytes: live, a film's flat parts and an interface fading
        // beside it take the same ~0.1–0.2 B/px; a floor between them lost
        // the film (promo720, pan720), so an animation next to a film that
        // goes on for 0.5 s is taken into its region (T62g).
        let touched: Vec<Cell> = changed.iter().filter(|c| c.bytes > 0).map(|c| (c.col, c.row)).collect();
        self.heat.push_back((at, dense.clone(), touched.clone()));
        let (mut count, mut warmth): (HashMap<Cell, usize>, HashMap<Cell, usize>) = (HashMap::new(), HashMap::new());
        for (_, dense, touched) in &self.heat {
            dense.iter().for_each(|t| *count.entry(*t).or_default() += 1);
            // A tile twice in a commit (a run's share and a JPEG's) counts once.
            touched.iter().collect::<HashSet<_>>().into_iter().for_each(|t| *warmth.entry(*t).or_default() += 1);
        }
        let commits = self.heat.len();
        let mut hot: HashSet<(u32, u32)> = dense.into_iter().filter(|t| count[t] * 2 >= commits).collect();
        let mut best: Vec<(u32, u32)> = Vec::new();
        while let Some(&start) = hot.iter().next() {
            hot.remove(&start);
            let (mut group, mut todo) = (Vec::new(), vec![start]);
            while let Some((c, r)) = todo.pop() {
                group.push((c, r));
                for next in [(c.wrapping_sub(1), r), (c + 1, r), (c, r.wrapping_sub(1)), (c, r + 1)] {
                    if hot.remove(&next) {
                        todo.push(next);
                    }
                }
            }
            if group.len() > best.len() {
                best = group;
            }
        }
        if self.bounds(&best).area() < MIN_AREA {
            return None;
        }
        // Warm and changed by this commit: a film's trail is not the film.
        let mut warm: HashSet<(u32, u32)> = touched.into_iter().filter(|t| warmth[t] * 2 >= commits).collect();
        best.iter().for_each(|t| {
            warm.remove(t);
        });
        let mut todo = best.clone();
        while let Some((c, r)) = todo.pop() {
            for next in [(c.wrapping_sub(1), r), (c + 1, r), (c, r.wrapping_sub(1)), (c, r + 1)] {
                if warm.remove(&next) {
                    best.push(next);
                    todo.push(next);
                }
            }
        }
        Some(self.bounds(&best))
    }

    /// The box of grid tiles `tiles`, cut to the window.
    fn bounds(&self, tiles: &[(u32, u32)]) -> Rect {
        let tiles: Vec<Rect> = tiles.iter().map(|&(col, row)| self.tile(&Change { col, row, bytes: 0 })).collect();
        let (x, y) = tiles.iter().fold((u32::MAX, u32::MAX), |(x, y), t| (x.min(t.x), y.min(t.y)));
        let (r, b) = tiles.iter().fold((0, 0), |(r, b), t| (r.max(t.x + t.w), b.max(t.y + t.h)));
        Rect::new(x, y, r.saturating_sub(x), b.saturating_sub(y))
    }

    /// Whether tile `c` barely compresses, as a film does.
    fn dense(&self, c: &Change) -> bool {
        let pixels = self.tile(c).area();
        pixels > 0 && f64::from(c.bytes) >= MIN_BYTES_PER_PIXEL * pixels as f64
    }

    /// The pixels of tile `c`, cut to the window.
    fn tile(&self, c: &Change) -> Rect {
        let x = (c.col * TILE).min(self.width);
        let y = (c.row * TILE).min(self.height);
        Rect::new(x, y, TILE.min(self.width - x), TILE.min(self.height - y))
    }
}

/// Whether `a` and `b` share a pixel.
fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Whether `a` lies inside `b`.
fn within(a: &Rect, b: &Rect) -> bool {
    a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h
}

/// Whether each edge of `a` lies within a tile of the same edge of `b`.
fn near(a: &Rect, b: &Rect) -> bool {
    let close = |p: u32, q: u32| p.abs_diff(q) <= TILE;
    close(a.x, b.x) && close(a.y, b.y) && close(a.x + a.w, b.x + b.w) && close(a.y + a.h, b.y + b.h)
}

#[cfg(test)]
mod tests {
    //! The thresholds, as the tests read them (T59):
    //! - hot: commits come at ≥ 10 a second (a gap of at most ~100 ms)
    //!   without a break for at least 0.5 s;
    //! - the rectangle is the bounding box of the changed tiles on the grid
    //!   and stays the same from commit to commit;
    //! - its area `w * h` is at least 256×144 = 36864 px (4×2 tiles is not,
    //!   4×3 tiles is);
    //! - its changed tiles take at least 0.6 zstd bytes per pixel;
    //! - none of its commits has `Moved`;
    //! - 150 ms without a change inside the region → lossless, 3 s → closed.

    use super::*;

    /// 1280×720: 20×12 tiles, the last row 16 px high.
    const W: u32 = 1280;
    const H: u32 = 720;
    /// Pixels in a whole tile.
    const PX: u32 = TILE * TILE;
    /// Bytes of a tile of noise (film): 0.85 bytes a pixel.
    const NOISE: u32 = PX * 85 / 100;
    /// Bytes of a tile of flat colour (an interface fading): 0.1 a pixel.
    const FLAT: u32 = PX / 10;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Tiles `cols`×`rows` from tile (`col`, `row`), each of `bytes`.
    fn tiles(col: u32, row: u32, cols: u32, rows: u32, bytes: u32) -> Vec<Change> {
        let mut out = Vec::new();
        for r in row..row + rows {
            for c in col..col + cols {
                out.push(Change { col: c, row: r, bytes });
            }
        }
        out
    }

    /// The pixels of tiles `cols`×`rows` from tile (`col`, `row`).
    fn rect(col: u32, row: u32, cols: u32, rows: u32) -> Rect {
        Rect::new(col * TILE, row * TILE, cols * TILE, rows * TILE)
    }

    /// Commits of `changed` every `every` from `from` to `to` after `t0`
    /// (both included); the region after each, with the time of the last.
    fn run(d: &mut Detector, t0: Instant, from: Duration, to: Duration, every: Duration, changed: &[Change], moved: bool) -> (Vec<Region>, Instant) {
        let (mut at, mut seen) = (from, Vec::new());
        while at <= to {
            seen.push(d.commit(t0 + at, changed, moved));
            at += every;
        }
        (seen, t0 + at - every)
    }

    /// A film of 5×3 tiles (320×192 at 128,128) at 30 a second for 700 ms:
    /// the detector must have opened its region (the control of the tests
    /// that say what is not a region).
    fn film(d: &mut Detector, t0: Instant) -> Instant {
        let (seen, last) = run(d, t0, ms(0), ms(700), ms(33), &tiles(2, 2, 5, 3, NOISE), false);
        assert_eq!(*seen.last().unwrap(), Region::Lossy(rect(2, 2, 5, 3)), "control: a film of 320×192 at 30 a second for 700 ms is a region");
        last
    }

    #[test]
    fn noisy_rect_is_a_region() {
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let film = tiles(2, 2, 5, 3, NOISE);
        let (early, _) = run(&mut d, t0, ms(0), ms(300), ms(33), &film, false);
        assert!(early.iter().all(|r| *r == Region::None), "a region before 0.5 s of film: {early:?}");
        let (later, _) = run(&mut d, t0, ms(330), ms(1500), ms(33), &film, false);
        let want = Region::Lossy(rect(2, 2, 5, 3));
        assert_eq!(later[later.len() - 1], want, "320×192 of noise at 30 a second for 1.5 s: a region of its tiles, as JPEG");
        // From 0.6 s on it is the region, the same rectangle at every commit.
        let from = (ms(600).as_millis() - ms(330).as_millis()).div_ceil(33) as usize;
        assert!(later[from..].iter().all(|r| *r == want), "the region came late or wandered: {:?}", &later[from..]);
    }

    #[test]
    fn ui_animation_is_not() {
        // A large interface animation, fast and long, but flat colours
        // (a panel fading, a menu sliding open): zstd packs it to 0.1 B/px.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let (seen, _) = run(&mut d, t0, ms(0), ms(1500), ms(16), &tiles(2, 2, 10, 6, FLAT), false);
        assert!(seen.iter().all(|r| *r == Region::None), "an interface animation of 0.1 B/px taken for a film: {:?}", seen.last());
        film(&mut Detector::new(W, H), t0);
    }

    #[test]
    fn scroll_is_not() {
        // A large list scrolling at 60 a second for 1.5 s, the rows it
        // brings in as noisy as a film: the encoder says `Moved`.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let (seen, _) = run(&mut d, t0, ms(0), ms(1500), ms(16), &tiles(2, 2, 10, 6, NOISE), true);
        assert!(seen.iter().all(|r| *r == Region::None), "scrolling (Moved) taken for a film: {:?}", seen.last());
        film(&mut Detector::new(W, H), t0);
    }

    #[test]
    fn still_150ms_lossless() {
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let last = film(&mut d, t0);
        let region = rect(2, 2, 5, 3);
        assert_eq!(d.tick(last + ms(100)), Region::Lossy(region), "100 ms without a change: still JPEG");
        // A cursor blinking far from the region is no change of the region.
        assert_eq!(d.commit(last + ms(120), &tiles(18, 10, 1, 1, NOISE), false), Region::Lossy(region), "a commit outside the region moved it or closed it");
        assert_eq!(d.tick(last + ms(200)), Region::Lossless(region), "200 ms without a change in the region: without loss, the same rectangle");
        assert_eq!(d.tick(last + ms(1000)), Region::Lossless(region), "1 s still: the region stays, without loss");
    }

    #[test]
    fn closed_after_3s() {
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let last = film(&mut d, t0);
        let region = rect(2, 2, 5, 3);
        assert_eq!(d.tick(last + ms(2800)), Region::Lossless(region), "2.8 s still: the region is not closed yet");
        assert_eq!(d.tick(last + ms(3200)), Region::None, "3.2 s still: the region is closed");
        // Closed means gone: a film starting again must be hot for 0.5 s again.
        let again = last + ms(3300);
        let (seen, _) = run(&mut d, again, ms(0), ms(300), ms(33), &tiles(2, 2, 5, 3, NOISE), false);
        assert!(seen.iter().all(|r| *r == Region::None), "a closed region came back at once: {seen:?}");
    }

    #[test]
    fn slow_rect_is_not() {
        let t0 = Instant::now();
        let film = tiles(2, 2, 5, 3, NOISE);
        let mut slow = Detector::new(W, H);
        let (seen, _) = run(&mut slow, t0, ms(0), ms(2000), ms(111), &film, false);
        assert!(seen.iter().all(|r| *r == Region::None), "9 commits a second taken for a film: {:?}", seen.last());
        let mut fast = Detector::new(W, H);
        let (seen, _) = run(&mut fast, t0, ms(0), ms(2000), ms(83), &film, false);
        assert_eq!(*seen.last().unwrap(), Region::Lossy(rect(2, 2, 5, 3)), "12 commits a second for 2 s is a region");
    }

    #[test]
    fn paced_film_is_a_region() {
        // T62h: a film of 30 frames a second on a slow path; the pace lets
        // through 8 a second: after each commit the window is held 90–140 ms
        // (no frame callback), then commits the program's next frame.
        let t0 = Instant::now();
        let film = tiles(2, 2, 5, 3, NOISE);
        let pauses = [ms(100), ms(140), ms(90), ms(120), ms(130), ms(110)];
        let (mut paced, mut unpaced, mut gaps) = (Detector::new(W, H), Detector::new(W, H), Vec::new());
        let (mut at, mut i, mut opened) = (ms(0), 0, None);
        while at <= ms(1000) {
            let region = paced.commit(t0 + at, &film, false);
            assert_eq!(unpaced.commit(t0 + at, &film, false), Region::None, "commits 8 a second with pauses over 100 ms, the pace not told: taken for a film");
            if opened.is_none() && region != Region::None {
                opened = Some((at, region));
            }
            let free = at + pauses[i % pauses.len()];
            paced.held(t0 + at, t0 + free);
            // The program's next frame after the window is free again.
            let next = ms(free.as_millis().div_ceil(33) as u64 * 33);
            gaps.push(next - at);
            (at, i) = (next, i + 1);
        }
        assert!(gaps.iter().any(|g| *g > ms(100)), "the harness: no pause over 100 ms: {gaps:?}");
        let rate = gaps.len() as f64 / at.as_secs_f64();
        assert!((7.0..=9.0).contains(&rate), "the harness: {rate} commits a second, not 8");
        let Some((when, region)) = opened else {
            panic!("a film of 30 a second held by the pace to 8 did not open by 1 s");
        };
        assert_eq!(region, Region::Lossy(rect(2, 2, 5, 3)), "the region of a paced film, opened at {when:?}");
    }

    #[test]
    fn short_burst_is_not() {
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let (seen, last) = run(&mut d, t0, ms(0), ms(400), ms(33), &tiles(2, 2, 5, 3, NOISE), false);
        assert!(seen.iter().all(|r| *r == Region::None), "0.4 s of film taken for a region: {seen:?}");
        assert_eq!(d.tick(last + ms(500)), Region::None, "a burst of 0.4 s became a region after it ended");
        film(&mut Detector::new(W, H), t0);
    }

    #[test]
    fn small_rect_is_not() {
        let t0 = Instant::now();
        // 4×2 tiles = 256×128 = 32768 px < 36864.
        let mut small = Detector::new(W, H);
        let (seen, _) = run(&mut small, t0, ms(0), ms(1500), ms(33), &tiles(2, 2, 4, 2, NOISE), false);
        assert!(seen.iter().all(|r| *r == Region::None), "256×128 taken for a region: {:?}", seen.last());
        // 4×3 tiles = 256×192 = 49152 px ≥ 36864.
        let mut big = Detector::new(W, H);
        let (seen, _) = run(&mut big, t0, ms(0), ms(1500), ms(33), &tiles(2, 2, 4, 3, NOISE), false);
        assert_eq!(*seen.last().unwrap(), Region::Lossy(rect(2, 2, 4, 3)), "256×192 of film is a region");
    }

    #[test]
    fn compressible_rect_is_not() {
        let t0 = Instant::now();
        let mut thin = Detector::new(W, H);
        let (seen, _) = run(&mut thin, t0, ms(0), ms(1500), ms(33), &tiles(2, 2, 5, 3, PX / 2), false);
        assert!(seen.iter().all(|r| *r == Region::None), "0.5 B/px taken for a film: {:?}", seen.last());
        let mut thick = Detector::new(W, H);
        let (seen, _) = run(&mut thick, t0, ms(0), ms(1500), ms(33), &tiles(2, 2, 5, 3, PX * 7 / 10), false);
        assert_eq!(*seen.last().unwrap(), Region::Lossy(rect(2, 2, 5, 3)), "0.7 B/px of film is a region");
    }

    #[test]
    fn crawling_rect_is_not() {
        // Noise that crawls a tile to the right every 5 commits (165 ms):
        // no stable rectangle, however it is gathered (a sprite, a window
        // of a game moving across).
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let mut seen = Vec::new();
        for i in 0..45u32 {
            seen.push(d.commit(t0 + ms(u64::from(i) * 33), &tiles(1 + i / 5, 2, 5, 3, NOISE), false));
        }
        assert!(seen.iter().all(|r| *r == Region::None), "a crawling rectangle taken for a region: {:?}", seen.last());
        film(&mut Detector::new(W, H), t0);
    }

    // T59b: live video. The film is not a clean rectangle of noise at every
    // commit: its edges stand still now and then, dark scenes compress,
    // the interface beside it changes too, the page scrolls, the player
    // moves, and the window may say nothing for a long time.

    /// A fixed stream of numbers 0..100 (xorshift): the same at every run.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % 100) as u32
        }
    }

    /// Noise in tiles `cols`×`rows` from (`col`, `row`); each of its four
    /// edges (a row or column of tiles) stands still in this frame with
    /// `drop` percent (dark edges, a still background around a person), so
    /// the box of the changed tiles jumps by a tile from frame to frame.
    fn ragged(dice: &mut Dice, col: u32, row: u32, cols: u32, rows: u32, drop: u32) -> Vec<Change> {
        let [left, top, right, bottom] = [(); 4].map(|_| dice.roll() < drop);
        tiles(col, row, cols, rows, NOISE)
            .into_iter()
            .filter(|c| !(left && c.col == col || top && c.row == row || right && c.col == col + cols - 1 || bottom && c.row == row + rows - 1))
            .collect()
    }

    /// Whether `inner` lies inside `outer`.
    fn inside(inner: &Rect, outer: &Rect) -> bool {
        inner.x >= outer.x && inner.y >= outer.y && inner.x + inner.w <= outer.x + outer.w && inner.y + inner.h <= outer.y + outer.h
    }

    /// Commits from `frames`, one every 33 ms from `t0`, each frame made by
    /// `frame(i)`; the regions after each and the time of the last.
    fn play(d: &mut Detector, t0: Instant, frames: u32, mut frame: impl FnMut(u32) -> Vec<Change>) -> (Vec<Region>, Instant) {
        let mut seen = Vec::new();
        for i in 0..frames {
            seen.push(d.commit(t0 + ms(u64::from(i) * 33), &frame(i), false));
        }
        (seen, t0 + ms(u64::from(frames.saturating_sub(1)) * 33))
    }

    /// The index of the first `Lossy` in `seen`, if it came by `by` (commits
    /// every 33 ms).
    fn opened_by(seen: &[Region], by: Duration) -> Option<(usize, Rect)> {
        let last = (by.as_millis() / 33) as usize;
        seen.iter().take(last + 1).enumerate().find_map(|(i, r)| match r {
            Region::Lossy(rect) => Some((i, *rect)),
            _ => None,
        })
    }

    /// Clean noise of `cols`×`rows` from (`col`, `row`) at 30 a second for
    /// 700 ms: the region is open on it (a control).
    fn film_at(d: &mut Detector, t0: Instant, col: u32, row: u32, cols: u32, rows: u32) -> Instant {
        let (seen, last) = run(d, t0, ms(0), ms(700), ms(33), &tiles(col, row, cols, rows, NOISE), false);
        assert_eq!(*seen.last().unwrap(), Region::Lossy(rect(col, row, cols, rows)), "control: clean noise for 700 ms is a region");
        last
    }

    #[test]
    fn ragged_film_opens_and_holds() {
        // 6×4 tiles of film whose edges each stand still in a frame with a
        // chance of 20%: in about 6 frames of 10 the box differs from the film.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        let (seen, _) = play(&mut d, t0, 60, |_| ragged(&mut dice, 2, 2, 6, 4, 20));
        let Some((at, got)) = opened_by(&seen, ms(1200)) else {
            panic!("a film with ragged edges did not open by 1.2 s: {:?}", &seen[..37]);
        };
        let film = rect(2, 2, 6, 4);
        assert!(inside(&rect(3, 3, 4, 2), &got) && inside(&got, &film), "the region {got:?} is not the film {film:?} within a tile");
        assert!(seen[at..].iter().all(|r| *r == Region::Lossy(got)), "the region blinked or wandered after it opened at commit {at}: {:?}", &seen[at..]);
    }

    #[test]
    fn dark_scenes_keep_count() {
        // Every third frame is a dark scene: 0.3 B/px, below the threshold.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let dark = PX * 3 / 10;
        let (seen, last) = play(&mut d, t0, 45, |i| tiles(2, 2, 5, 3, if i % 3 == 2 { dark } else { NOISE }));
        let film = rect(2, 2, 5, 3);
        let Some((at, got)) = opened_by(&seen, ms(1200)) else {
            panic!("dark frames among the film kept it from opening by 1.2 s: {:?}", &seen[..37]);
        };
        assert_eq!(got, film, "the region of a film with dark frames");
        assert!(seen[at..].iter().all(|r| *r == Region::Lossy(film)), "a dark frame closed the open region: {:?}", &seen[at..]);
        // An open region through 400 ms of a dark scene: still the film.
        let (seen, _) = run(&mut d, last, ms(33), ms(433), ms(33), &tiles(2, 2, 5, 3, dark), false);
        assert!(seen.iter().all(|r| *r == Region::Lossy(film)), "a dark scene of 400 ms lost the region: {seen:?}");
    }

    #[test]
    fn rare_ui_commit_keeps_count() {
        // Between film frames, now and then a commit of a blinking cursor
        // alone, far from the film: not filmlike, but no reason to start over.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let film = tiles(2, 2, 5, 3, NOISE);
        let mut seen = Vec::new();
        for i in 0..45u64 {
            seen.push(d.commit(t0 + ms(i * 33), &film, false));
            if i % 6 == 3 {
                d.commit(t0 + ms(i * 33 + 10), &tiles(18, 10, 1, 1, FLAT), false);
            }
        }
        let Some((at, got)) = opened_by(&seen, ms(1200)) else {
            panic!("a cursor blinking beside the film kept it from opening by 1.2 s: {:?}", &seen[..37]);
        };
        assert_eq!(got, rect(2, 2, 5, 3), "the region of a film with a cursor beside it");
        assert!(seen[at..].iter().all(|r| *r == Region::Lossy(got)), "the region blinked after it opened: {:?}", &seen[at..]);
    }

    #[test]
    fn ui_beside_does_not_grow_region() {
        // A film of 5×3 tiles; a button next to it (the tile right of the
        // film) blinks every 500 ms, a timer under it ticks every second,
        // a spinner far off turns at every frame.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let (seen, _) = play(&mut d, t0, 60, |i| {
            let mut out = tiles(2, 2, 5, 3, NOISE);
            if i % 15 == 0 {
                out.push(Change { col: 7, row: 3, bytes: NOISE });
            }
            if i % 30 == 0 {
                out.extend(tiles(2, 5, 2, 1, NOISE));
            }
            out.push(Change { col: 15, row: 9, bytes: NOISE });
            out
        });
        let film = rect(2, 2, 5, 3);
        let Some((at, _)) = opened_by(&seen, ms(1200)) else {
            panic!("the interface beside the film kept it from opening by 1.2 s: {:?}", &seen[..37]);
        };
        assert!(seen[at..].iter().all(|r| *r == Region::Lossy(film)), "the region took in the interface beside the film or blinked: {:?}", &seen[at..]);
    }

    #[test]
    fn scroll_over_open_region_goes_lossless() {
        // A film on a web page; the page scrolls by 3 tiles (the encoder
        // says `Moved`), then the film plays on at its new place.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let last = film_at(&mut d, t0, 2, 4, 5, 3);
        let old = rect(2, 4, 5, 3);
        let scroll = tiles(0, 6, 20, 2, NOISE);
        assert_eq!(d.commit(last + ms(16), &scroll, true), Region::Lossless(old), "scrolling over the open region: at once without loss");
        let (during, end) = run(&mut d, last, ms(32), ms(250), ms(16), &scroll, true);
        assert!(during.iter().all(|r| !matches!(r, Region::Lossy(_))), "text scrolling over the region went as JPEG: {during:?}");
        let (after, _) = run(&mut d, end, ms(33), ms(1500), ms(33), &tiles(2, 1, 5, 3, NOISE), false);
        assert!(!after.contains(&Region::Lossy(old)), "the old place went JPEG again after the scroll: {after:?}");
        assert_eq!(*after.last().unwrap(), Region::Lossy(rect(2, 1, 5, 3)), "the film at its new place after the scroll is not the region");
    }

    #[test]
    fn region_follows_shifted_video() {
        // The player moved 3 tiles right (the window was laid out anew),
        // half over its old place.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let last = film_at(&mut d, t0, 2, 2, 5, 3);
        let (seen, _) = run(&mut d, last, ms(33), ms(1200), ms(33), &tiles(5, 2, 5, 3, NOISE), false);
        assert_eq!(*seen.last().unwrap(), Region::Lossy(rect(5, 2, 5, 3)), "the region did not follow the film 3 tiles over: {:?}", seen.last());
    }

    #[test]
    fn region_follows_video_far_away() {
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let last = film_at(&mut d, t0, 2, 2, 5, 3);
        let (seen, _) = run(&mut d, last, ms(33), ms(1200), ms(33), &tiles(12, 7, 5, 3, NOISE), false);
        assert_eq!(*seen.last().unwrap(), Region::Lossy(rect(12, 7, 5, 3)), "the old region held the film at its new place off: {:?}", seen.last());
    }

    #[test]
    fn interface_in_left_region_is_not_jpeg() {
        // The film ended; a static page stands in its place, a button on it
        // lights up on hover (flat colour) ten times a second.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let last = film_at(&mut d, t0, 2, 2, 5, 3);
        let (seen, _) = run(&mut d, last, ms(100), ms(1500), ms(100), &tiles(3, 3, 2, 1, FLAT), false);
        let from = 9; // 1 s after the film ended
        assert!(seen[from..].iter().all(|r| !matches!(r, Region::Lossy(_))), "the interface in place of an ended film still goes JPEG: {:?}", &seen[from..]);
    }

    #[test]
    fn long_pause_without_tick_closes_first() {
        // The window said nothing for 10 s (no commit, no tick): the region
        // is closed by then, the first change after it gets no JPEG.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let last = film_at(&mut d, t0, 2, 2, 5, 3);
        assert_eq!(d.commit(last + ms(10_000), &tiles(3, 3, 1, 1, FLAT), false), Region::None, "a region after 10 s of silence came back as JPEG at the first change");
        let (seen, _) = run(&mut d, last + ms(10_033), ms(0), ms(300), ms(33), &tiles(2, 2, 5, 3, NOISE), false);
        assert!(seen.iter().all(|r| *r == Region::None), "after a pause of 10 s the film was a region again without 0.5 s of heat: {seen:?}");
        // A pause shorter than 3 s: the region is still there.
        let mut short = Detector::new(W, H);
        let last = film_at(&mut short, t0, 2, 2, 5, 3);
        assert_eq!(short.commit(last + ms(2900), &tiles(2, 2, 5, 3, NOISE), false), Region::Lossy(rect(2, 2, 5, 3)), "a pause of 2.9 s closed the region");
    }

    // T62e: live, a camera panning over a picture (pan720 in Chrome).
    // The tile encoder finds part of the film's own motion as `Moved`;
    // each such commit started the count over, and once open the region
    // was taken for scrolled and stayed without loss to the end.

    #[test]
    fn a_film_panning_is_not_a_scroll() {
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let film = tiles(2, 2, 10, 6, NOISE);
        // A strip of 2×1 tiles of it found moved at every frame.
        let pan = [Rect::new(4 * TILE, 3 * TILE, 2 * TILE, TILE)];
        assert!(!d.scrolls(&film, &pan), "a move of 128×64 in a film of 640×384 changing densely taken for a scroll");
        let mut seen = Vec::new();
        for i in 0..45u64 {
            let scrolls = d.scrolls(&film, &pan);
            seen.push(d.commit(t0 + ms(i * 33), &film, scrolls));
        }
        let Some((at, got)) = opened_by(&seen, ms(1200)) else {
            panic!("a panning film did not open by 1.2 s: {:?}", &seen[..37]);
        };
        assert_eq!(got, rect(2, 2, 10, 6), "the region of a panning film");
        assert!(seen[at..].iter().all(|r| *r == Region::Lossy(got)), "the region of a panning film went without loss: {:?}", &seen[at..]);
    }

    #[test]
    fn a_page_scrolling_is_a_scroll() {
        let d = Detector::new(W, H);
        // The page moves around a film of 5×3 tiles: more than it changes.
        let page = [Rect::new(0, 0, W, 2 * TILE), Rect::new(0, 5 * TILE, W, 3 * TILE)];
        assert!(d.scrolls(&tiles(2, 2, 5, 3, NOISE), &page), "a page moving 5 times the film's area not taken for a scroll");
        // A list of text: a move, little changed.
        assert!(d.scrolls(&tiles(2, 9, 10, 1, FLAT), &[Rect::new(2 * TILE, 2 * TILE, 10 * TILE, 7 * TILE)]), "a list scrolling not taken for a scroll");
        assert!(!d.scrolls(&tiles(2, 2, 5, 3, NOISE), &[]), "a commit without moves taken for a scroll");
    }

    // T62g: live, a promo film (an interface, gradients) whose decoded
    // frames compress to ~0.2 B/px but for one band: the region was that
    // band, 64–128 lines of 720, and the rest of the film went without
    // loss at every frame.

    /// Tiles `cols`×`rows` from (`col`, `row`) at `bytes`, and a denser
    /// core of `core` in them.
    fn flat_film(col: u32, row: u32, cols: u32, rows: u32, bytes: u32, core: &[Change]) -> Vec<Change> {
        let rest = tiles(col, row, cols, rows, bytes).into_iter();
        let mut out: Vec<Change> = rest.filter(|c| !core.iter().any(|k| k.col == c.col && k.row == c.row)).collect();
        out.extend_from_slice(core);
        out
    }

    #[test]
    fn region_takes_the_flat_rest_of_the_film() {
        // 10×6 tiles changing at every frame at 0.2 B/px around a band of
        // 10×1 of noise: the region is the whole film.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let film = flat_film(2, 2, 10, 6, PX / 5, &tiles(2, 4, 10, 1, NOISE));
        let (seen, _) = run(&mut d, t0, ms(0), ms(1500), ms(33), &film, false);
        assert_eq!(*seen.last().unwrap(), Region::Lossy(rect(2, 2, 10, 6)), "a film flat but for a band: the region is its band only");
    }

    #[test]
    fn a_band_of_the_film_does_not_shrink_its_region() {
        // The whole film opened the region; then for a second a scene in
        // which only a band of it changes (the rest dark, standing).
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let (seen, last) = run(&mut d, t0, ms(0), ms(700), ms(33), &tiles(2, 2, 10, 6, NOISE), false);
        let film = rect(2, 2, 10, 6);
        assert_eq!(*seen.last().unwrap(), Region::Lossy(film), "control: 10×6 tiles of film for 700 ms is a region");
        let (seen, _) = run(&mut d, last, ms(33), ms(1500), ms(33), &tiles(2, 4, 10, 1, NOISE), false);
        assert!(seen.iter().all(|r| *r == Region::Lossy(film)), "a scene changing a band of the film shrank its region: {:?}", seen.last());
    }

    #[test]
    fn flat_film_without_a_dense_core_is_not() {
        // The same film with no band of noise: an interface, not a film.
        let t0 = Instant::now();
        let mut d = Detector::new(W, H);
        let (seen, _) = run(&mut d, t0, ms(0), ms(1500), ms(33), &tiles(2, 2, 10, 6, PX / 5), false);
        assert!(seen.iter().all(|r| *r == Region::None), "0.2 B/px with no dense core taken for a film: {:?}", seen.last());
        // A dense core under the least area does not make one either.
        let mut small = Detector::new(W, H);
        let film = flat_film(2, 2, 10, 6, PX / 5, &tiles(4, 4, 2, 2, NOISE));
        let (seen, _) = run(&mut small, t0, ms(0), ms(1500), ms(33), &film, false);
        assert!(seen.iter().all(|r| *r == Region::None), "a dense core of 128×128 in a flat animation taken for a film: {:?}", seen.last());
    }
}
