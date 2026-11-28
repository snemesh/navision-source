// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The server side: a window's commits in, the tiles the client lacks out
//! (the steps are in the crate's documentation).

use crate::{
    frame::{Frame, FrameError},
    hash::{Hashes, Segments},
    pack::{self, Codec},
    scroll::{self, Move},
    Rect, Tile, TILE,
};
use nova_remote_protocol::surface::{SurfaceId, SurfaceUpdate, BATCH_BYTES};
use std::{num::NonZeroUsize, ops::Range};

/// Damaged tiles below which hashing stays on one thread (a quarter of a
/// 1080p window: below it, starting threads costs more than they save).
const FEW_TILES: usize = 128;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub codec: Codec,
    /// Look for scrolling ([`crate::Tile::Moved`]).
    pub scroll: bool,
    /// Threads that compress one commit's pixels. The caller decides: the
    /// server shares its cores between windows and everything else.
    pub threads: NonZeroUsize,
}

impl Default for Config {
    /// zstd at level 1: on interface pixels it packs nearly as well as the
    /// default level 3 at about twice the speed (the bench prints both).
    fn default() -> Self {
        Self { codec: Codec::Zstd { level: 1 }, scroll: true, threads: NonZeroUsize::MIN }
    }
}

/// What one commit cost, for logs and the bench.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Tiles the damage touched.
    pub damaged: u32,
    /// Of them, tiles whose pixels the client did not have.
    pub changed: u32,
    /// Pixels the content moved by, if a move was sent: rows, or columns
    /// for a sideways move (the first move of several).
    pub moved: Option<i64>,
    /// Pixel bytes of the changed tiles, before compression.
    pub raw_bytes: u64,
    /// Tile bytes after compression.
    pub bytes: u64,
}

/// One commit's tiles, cut into batches of at most [`BATCH_BYTES`].
#[derive(Clone, Debug, Default)]
pub struct Commit {
    pub batches: Vec<Vec<Tile>>,
    pub stats: Stats,
}

impl Commit {
    /// As the updates of the surface's stream, the last one `done`. A
    /// commit that changed nothing is one empty update: the client still
    /// says it presented it, which lets the program draw again.
    pub fn updates(self, id: SurfaceId, serial: u64) -> Vec<SurfaceUpdate> {
        let mut batches = self.batches;
        if batches.is_empty() {
            batches.push(Vec::new());
        }
        let last = batches.len() - 1;
        batches.into_iter().enumerate().map(|(i, tiles)| SurfaceUpdate { id, serial, tiles, done: i == last, at_us: 0 }).collect()
    }
}

/// One window's encoder: what the client has, as hashes.
#[derive(Debug)]
pub struct Encoder {
    config: Config,
    /// The client's copy, or `None` when it has nothing (new, resized, or
    /// it asked for everything again).
    client: Option<Hashes>,
    /// The commit being encoded, valid on damaged tiles.
    fresh: Hashes,
    /// The buffer size the client's copy has.
    size: (u32, u32),
    /// Tiles of the grid whose client copy is not what its hashes say
    /// ([`Encoder::forget_rect`]): sent with the next commit damaged there.
    forgotten: Vec<bool>,
}

impl Encoder {
    pub fn new(config: Config) -> Self {
        Self { config, client: None, fresh: Hashes::new(0, 0, config.scroll), size: (0, 0), forgotten: Vec::new() }
    }

    /// The client lost its copy: the next commit is sent whole.
    pub fn forget(&mut self) {
        self.client = None;
    }

    /// The client's copy of the tiles `rect` (buffer pixels) reaches is
    /// not what it was sent (a JPEG drawn over it): the next commit damaged
    /// there sends them again, and only them. Clipped to the buffer.
    pub fn forget_rect(&mut self, rect: Rect) {
        let (width, height) = self.size;
        let (x1, y1) = (rect.x.saturating_add(rect.w).min(width), rect.y.saturating_add(rect.h).min(height));
        if self.client.is_none() || rect.x >= x1 || rect.y >= y1 {
            return;
        }
        let across = width.div_ceil(TILE) as usize;
        self.forgotten.resize(across * height.div_ceil(TILE) as usize, false);
        for t in rect.y / TILE..y1.div_ceil(TILE) {
            for c in rect.x / TILE..x1.div_ceil(TILE) {
                self.forgotten[t as usize * across + c as usize] = true;
            }
        }
    }

    /// The tiles that bring the client's copy to `frame`, whose program
    /// said `damage` changed (buffer pixels). The first commit, a new
    /// size and a commit after [`Encoder::forget`] go whole.
    pub fn encode(&mut self, frame: &Frame, damage: &[Rect]) -> Result<Commit, FrameError> {
        let (width, height) = (frame.width, frame.height);
        let grid = (width.div_ceil(TILE), height.div_ceil(TILE));
        let known = self.client.is_some() && self.size == (width, height);
        if self.size != (width, height) {
            self.fresh = Hashes::new(width, height, self.config.scroll);
        }
        if !known {
            self.forgotten.clear();
        }
        let forgotten = std::mem::take(&mut self.forgotten);
        let forgot = |i: usize| forgotten.get(i).copied().unwrap_or(false);
        self.size = (width, height);
        let mut damaged = vec![false; grid.0 as usize * grid.1 as usize];
        let at = |c: u32, t: u32| t as usize * grid.0 as usize + c as usize;
        if known {
            for r in damage {
                let (x1, y1) = (r.x.saturating_add(r.w).min(width), r.y.saturating_add(r.h).min(height));
                if r.x >= x1 || r.y >= y1 {
                    continue;
                }
                for t in r.y / TILE..y1.div_ceil(TILE) {
                    for c in r.x / TILE..x1.div_ceil(TILE) {
                        damaged[at(c, t)] = true;
                    }
                }
            }
        } else {
            damaged.fill(true);
        }
        let tiles: Vec<(u32, u32)> = (0..grid.1).flat_map(|t| (0..grid.0).map(move |c| (c, t))).filter(|&(c, t)| damaged[at(c, t)]).collect();
        // A thread costs tens of microseconds to start and a tile a few to
        // hash: a cursor or a clock is hashed on this thread.
        let threads = if tiles.len() < FEW_TILES { 1 } else { self.config.threads.get() };
        self.fresh.hash_damaged(frame, &damaged, threads);
        let mut stats = Stats { damaged: tiles.len() as u32, ..Stats::default() };

        // Tiles a sideways move reached: what the client has there is in
        // the hashes of their columns, no longer of their rows.
        let mut sideways = vec![false; damaged.len()];
        // A move could carry a forgotten tile's pixels where the hashes
        // say the client has them right: no moves while any is pending.
        let moves = match (&mut self.client, known && self.config.scroll && !forgotten.contains(&true)) {
            (Some(client), true) => find_moves(client, &self.fresh, damage, &tiles, (width, height), &mut sideways),
            _ => Vec::new(),
        };
        let changed: Vec<(u32, u32)> = match &self.client {
            Some(client) if known => {
                tiles.iter().copied().filter(|&(c, t)| forgot(at(c, t)) || differs(client, &self.fresh, c, t, sideways[at(c, t)])).collect()
            }
            _ => tiles.clone(),
        };
        stats.changed = changed.len() as u32;
        stats.moved = moves.first().map(|&(_, shift)| shift);

        let mut out: Vec<Tile> = moves.into_iter().map(|(tile, _)| tile).collect();
        let (solids, runs) = runs(frame, &changed);
        out.extend(solids);
        let packed = pack_runs(frame, &runs, self.config);
        for tile in &packed {
            if let Tile::Pixels { rect, data, .. } = tile {
                stats.raw_bytes += rect.area() * 4;
                stats.bytes += data.len() as u64;
            }
        }
        out.extend(packed);

        // The client will have this commit on every damaged tile.
        let mut client = match self.client.take() {
            Some(c) if known => c,
            _ => Hashes::new(width, height, self.config.scroll),
        };
        for &(c, t) in &tiles {
            client.take_tile(&self.fresh, c, t);
        }
        self.client = Some(client);
        self.forgotten = forgotten;
        for &(c, t) in &tiles {
            if let Some(f) = self.forgotten.get_mut(at(c, t)) {
                *f = false;
            }
        }
        Ok(Commit { batches: batch(out), stats })
    }
}

/// Whether tile (`c`, `t`) hashes differently in `fresh` than in what the
/// client has: by its columns where a sideways move reached it.
fn differs(client: &Hashes, fresh: &Hashes, c: u32, t: u32, sideways: bool) -> bool {
    if sideways { !client.columns.same_tile(&fresh.columns, c, t) } else { !client.rows.same_tile(&fresh.rows, c, t) }
}

/// Moves of the damage's content that leave fewer tiles to send, applied to
/// `client` in the order the client will apply them, each with its shift.
/// Each damaged rectangle is looked at on its own (one pane of a window
/// scrolls, the other does not), and so is the whole damage when its tiles
/// fill one rectangle (a program may damage a scrolled area in strips). A
/// rectangle reaching a tile that an earlier move reached is left alone:
/// the client has already moved that tile's pixels. Tiles a sideways move
/// reached are marked in `sideways`.
fn find_moves(
    client: &mut Hashes,
    fresh: &Hashes,
    damage: &[Rect],
    tiles: &[(u32, u32)],
    size: (u32, u32),
    sideways: &mut [bool],
) -> Vec<(Tile, i64)> {
    let across = size.0.div_ceil(TILE);
    let at = |c: u32, t: u32| t as usize * across as usize + c as usize;
    let mut rects: Vec<(Range<u32>, Range<u32>)> = Vec::new();
    if damage.len() > 1 && !tiles.is_empty() {
        let (c0, t0) = tiles.iter().fold((u32::MAX, u32::MAX), |(c, t), &(x, y)| (c.min(x), t.min(y)));
        let (c1, t1) = tiles.iter().fold((0, 0), |(c, t), &(x, y)| (c.max(x + 1), t.max(y + 1)));
        if tiles.len() as u32 == (c1 - c0) * (t1 - t0) {
            rects.push((c0..c1, t0..t1));
        }
    }
    for r in damage {
        let (x1, y1) = (r.x.saturating_add(r.w).min(size.0), r.y.saturating_add(r.h).min(size.1));
        if r.x < x1 && r.y < y1 {
            rects.push((r.x / TILE..x1.div_ceil(TILE), r.y / TILE..y1.div_ceil(TILE)));
        }
    }
    let mut moved = vec![false; sideways.len()];
    let mut out = Vec::new();
    for (cols, rows) in rects {
        let area: Vec<(u32, u32)> = rows.clone().flat_map(|t| cols.clone().map(move |c| (c, t))).collect();
        if area.iter().any(|&(c, t)| moved[at(c, t)]) {
            continue;
        }
        let Some((tile, shift, side)) = find_move(client, fresh, cols, rows, &area, size) else {
            continue;
        };
        for &(c, t) in &area {
            moved[at(c, t)] = true;
            sideways[at(c, t)] = side;
        }
        out.push((tile, shift));
    }
    out
}

/// A move of the content of tiles `cols` × `rows` (all of them `area`) that
/// leaves fewer of them to send, applied to `client`, with its shift and
/// whether it is sideways. Up or down when the rectangle is two tiles high
/// or more, else sideways when it is two tiles wide or more: within one
/// tile a move leaves that tile to send all the same.
fn find_move(client: &mut Hashes, fresh: &Hashes, cols: Range<u32>, rows: Range<u32>, area: &[(u32, u32)], size: (u32, u32)) -> Option<(Tile, i64, bool)> {
    let (width, height) = size;
    let before = area.iter().filter(|&&(c, t)| !client.rows.same_tile(&fresh.rows, c, t)).count();
    if rows.len() >= 2 {
        let lines = rows.start * TILE..(rows.end * TILE).min(height);
        if let Some(m) = take_better(&mut client.rows, &fresh.rows, cols.clone(), lines, area, before) {
            let (x0, x1) = (m.cols.start * TILE, (m.cols.end * TILE).min(width));
            let from = (i64::from(m.dst.start) - m.shift) as u32;
            return Some((Tile::Moved { rect: Rect::new(x0, m.dst.start, x1 - x0, m.dst.len() as u32), from: (x0, from) }, m.shift, false));
        }
    }
    if cols.len() >= 2 {
        // The window on its side: its pixel columns over the rows of tiles.
        let lines = cols.start * TILE..(cols.end * TILE).min(width);
        let m = take_better(&mut client.columns, &fresh.columns, rows, lines, area, before)?;
        let (y0, y1) = (m.cols.start * TILE, (m.cols.end * TILE).min(height));
        let from = (i64::from(m.dst.start) - m.shift) as u32;
        return Some((Tile::Moved { rect: Rect::new(m.dst.start, y0, m.dst.len() as u32, y1 - y0), from: (from, y0) }, m.shift, true));
    }
    None
}

/// The likeliest move of lines `lines` of grid `client` over its columns
/// `cols`, applied to it, if it leaves fewer tiles of `area` differing from
/// `fresh` than `before`.
fn take_better(client: &mut Segments, fresh: &Segments, cols: Range<u32>, lines: Range<u32>, area: &[(u32, u32)], before: usize) -> Option<Move> {
    let guess = scroll::guess(client, fresh, cols, lines)?;
    let mut moved = client.clone();
    moved.shift(guess.cols.clone(), guess.dst.clone(), guess.shift);
    let after = area.iter().filter(|&&(c, t)| !moved.same_tile(fresh, c, t)).count();
    if after >= before {
        return None;
    }
    *client = moved;
    Some(guess)
}

/// The changed tiles as rectangles: tiles of one colour as [`Tile::Solid`]
/// (neighbours of the same colour in a row joined), the rest as runs of
/// neighbouring tiles in a row, to be compressed together.
fn runs(frame: &Frame, changed: &[(u32, u32)]) -> (Vec<Tile>, Vec<Rect>) {
    let rect_of = |c: u32, t: u32| {
        let (x, y) = (c * TILE, t * TILE);
        Rect::new(x, y, TILE.min(frame.width - x), TILE.min(frame.height - y))
    };
    let (mut solids, mut runs) = (Vec::new(), Vec::new());
    let mut last: Option<(u32, u32, Option<[u8; 4]>)> = None;
    for &(c, t) in changed {
        let rect = rect_of(c, t);
        let colour = frame.solid(rect);
        let joins = last.is_some_and(|(lc, lt, lcol)| lt == t && lc + 1 == c && lcol == colour);
        let grown = match (joins, colour) {
            (true, Some(_)) => solids.last_mut().map(|s: &mut Tile| grow(s, rect)).is_some(),
            (true, None) => runs.last_mut().map(|r: &mut Rect| r.w += rect.w).is_some(),
            _ => false,
        };
        if !grown {
            match colour {
                Some(color) => solids.push(Tile::Solid { rect, color }),
                None => runs.push(rect),
            }
        }
        last = Some((c, t, colour));
    }
    (solids, runs)
}

fn grow(tile: &mut Tile, by: Rect) {
    if let Tile::Solid { rect, .. } = tile {
        rect.w += by.w;
    }
}

/// The runs' pixels compressed, on up to `config.threads` threads, in order.
fn pack_runs(frame: &Frame, runs: &[Rect], config: Config) -> Vec<Tile> {
    let pack_all = |runs: &[Rect]| {
        let mut raw = Vec::new();
        runs.iter()
            .map(|&rect| {
                frame.copy(rect, &mut raw);
                let (encoding, data) = pack::pack(config.codec, &raw);
                Tile::Pixels { rect, encoding, data }
            })
            .collect::<Vec<_>>()
    };
    let threads = config.threads.get().min(runs.len());
    if threads <= 1 {
        return pack_all(runs);
    }
    let per = runs.len().div_ceil(threads);
    std::thread::scope(|s| {
        let parts: Vec<_> = runs.chunks(per).map(|part| s.spawn(move || pack_all(part))).collect();
        // A panic in a packer is a bug here; it reaches the caller's thread.
        parts.into_iter().flat_map(|p| p.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

/// Tiles cut into batches of at most [`BATCH_BYTES`] of pixel bytes; a
/// move stays first, before the tiles it must precede.
fn batch(tiles: Vec<Tile>) -> Vec<Vec<Tile>> {
    let mut batches = Vec::new();
    let (mut now, mut bytes) = (Vec::new(), 0);
    for tile in tiles {
        let size = match &tile {
            Tile::Pixels { data, .. } | Tile::Jpeg { data, .. } => data.len(),
            _ => 32,
        };
        if !now.is_empty() && bytes + size > BATCH_BYTES {
            batches.push(std::mem::take(&mut now));
            bytes = 0;
        }
        bytes += size;
        now.push(tile);
    }
    if !now.is_empty() {
        batches.push(now);
    }
    batches
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod t62b;
