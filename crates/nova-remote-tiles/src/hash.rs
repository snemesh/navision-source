// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the encoder remembers of the client's copy: one xxh3 hash per
//! 64-pixel segment of every row ([`Segments`]), 1/32 of the pixel bytes.
//! A tile is unchanged when its rows' segments hash the same; a row of the
//! damaged columns has a key for finding scrolling ([`Segments::key`]).
//! For sideways scrolling the same is kept of the window's pixel columns
//! ([`Hashes`]), another 1/32.

use crate::{frame::Frame, TILE};
use xxhash_rust::xxh3::xxh3_64;

/// Hashes of a window's row segments, `cols` per row; or, turned, of the
/// window on its side: its pixel columns cut at every row of tiles, one
/// "row" per pixel column and one "column" per row of tiles. A turned grid
/// finds sideways moves the way the other finds vertical ones.
#[derive(Clone, Debug)]
pub(crate) struct Segments {
    pub cols: u32,
    pub height: u32,
    turned: bool,
    hashes: Vec<u64>,
}

impl Segments {
    pub fn new(width: u32, height: u32) -> Self {
        Self::grid(width.div_ceil(TILE), height, false)
    }

    /// The grid of a `width` × `height` window turned on its side.
    pub fn turned(width: u32, height: u32) -> Self {
        Self::grid(height.div_ceil(TILE), width, true)
    }

    fn grid(cols: u32, height: u32, turned: bool) -> Self {
        Self { cols, height, turned, hashes: vec![0; cols as usize * height as usize] }
    }

    /// Where segment `col` of row `y` is: row after row, or turned, row of
    /// tiles after row of tiles, so that hashing a row of tiles fills one
    /// run of both grids.
    fn at(&self, col: u32, y: u32) -> usize {
        if self.turned { col as usize * self.height as usize + y as usize } else { y as usize * self.cols as usize + col as usize }
    }

    /// Grid column and band of tiles of the window's tile (`col`, `row`).
    fn cell(&self, col: u32, row: u32) -> (u32, u32) {
        if self.turned { (row, col) } else { (col, row) }
    }

    pub fn get(&self, col: u32, y: u32) -> u64 {
        self.hashes[self.at(col, y)]
    }

    /// Hash the rows of tile (`col`, `row`) of `frame` into place.
    #[cfg(test)]
    pub fn hash_tile(&mut self, frame: &Frame, col: u32, row: u32) {
        let x0 = col * TILE;
        let x1 = (x0 + TILE).min(frame.width);
        for y in row * TILE..((row + 1) * TILE).min(frame.height) {
            let i = self.at(col, y);
            self.hashes[i] = xxh3_64(frame.row(y, x0, x1));
        }
    }

    /// Hash the rows of every tile that `damaged` (one flag per tile, row
    /// after row of tiles) marks, bands of tile rows on up to `threads`
    /// threads: a 4K frame is 130 000 segments. The tiles' pixel columns go
    /// into the turned grid `columns` in the same pass, unless it is empty:
    /// a second pass down the frame would cost twice the rows' time.
    pub fn hash_damaged(&mut self, frame: &Frame, damaged: &[bool], threads: usize, columns: &mut Segments) {
        let band = self.cols as usize * TILE as usize;
        if band == 0 {
            return;
        }
        let cols = self.cols;
        // An empty grid has no runs: its height may be 0.
        let mut across = columns.hashes.chunks_mut((columns.height as usize).max(1));
        let bands: Vec<Band> = self.hashes.chunks_mut(band).enumerate().map(|(t, h)| (t as u32, h, across.next())).collect();
        let hash_band = |(t, hashes, mut across): Band| {
            for c in 0..cols {
                if !damaged[(t * cols + c) as usize] {
                    continue;
                }
                let x0 = c * TILE;
                let x1 = (x0 + TILE).min(frame.width);
                let column = across.as_deref_mut().map(|h| &mut h[x0 as usize..x1 as usize]);
                let mut lanes = Lanes::default();
                for (dy, row) in hashes.chunks_mut(cols as usize).enumerate() {
                    let px = frame.row(t * TILE + dy as u32, x0, x1);
                    row[c as usize] = xxh3_64(px);
                    if column.is_some() {
                        lanes.add(px);
                    }
                }
                if let Some(h) = column {
                    lanes.put(h);
                }
            }
        };
        let threads = threads.clamp(1, bands.len().max(1));
        if threads == 1 {
            bands.into_iter().for_each(hash_band);
            return;
        }
        let per = bands.len().div_ceil(threads);
        let mut bands = bands.into_iter();
        std::thread::scope(|s| {
            for _ in 0..threads {
                let part: Vec<_> = bands.by_ref().take(per).collect();
                let hash_band = &hash_band;
                s.spawn(move || part.into_iter().for_each(hash_band));
            }
        });
    }

    /// Take the window's tile (`col`, `row`) from `other`.
    pub fn take_tile(&mut self, other: &Segments, col: u32, row: u32) {
        let (c, band) = self.cell(col, row);
        for y in band * TILE..((band + 1) * TILE).min(self.height) {
            let i = self.at(c, y);
            self.hashes[i] = other.hashes[i];
        }
    }

    /// Whether the window's tile (`col`, `row`) hashes the same as in `other`.
    pub fn same_tile(&self, other: &Segments, col: u32, row: u32) -> bool {
        let (c, band) = self.cell(col, row);
        (band * TILE..((band + 1) * TILE).min(self.height)).all(|y| self.get(c, y) == other.get(c, y))
    }

    /// One key for row `y` over columns `cols`.
    pub fn key(&self, y: u32, cols: std::ops::Range<u32>) -> u64 {
        cols.map(|c| self.get(c, y)).fold(0x9e37_79b9_7f4a_7c15, |k, h| (k ^ h).wrapping_mul(0x0100_0000_01b3).rotate_left(29))
    }

    /// Rows `dst` of columns `cols` become what rows `dst - shift` were:
    /// pixels moved by `shift` rows (down when positive; on a turned grid,
    /// columns, right when positive), as the client will move them.
    pub fn shift(&mut self, cols: std::ops::Range<u32>, dst: std::ops::Range<u32>, shift: i64) {
        let mut copy = |y: u32| {
            let from = (i64::from(y) - shift) as u32;
            for c in cols.clone() {
                let (to, src) = (self.at(c, y), self.at(c, from));
                self.hashes[to] = self.hashes[src];
            }
        };
        // Moving down reads rows above, which must not be overwritten first.
        if shift > 0 {
            dst.rev().for_each(&mut copy);
        } else {
            dst.for_each(&mut copy);
        }
    }
}

/// A row of tiles to hash: its number, its rows' segments, and its run of
/// the turned grid if there is one.
type Band<'a> = (u32, &'a mut [u64], Option<&'a mut [u64]>);

/// The hashes of a tile's pixel columns while its rows go by: two 32-bit
/// halves per column, so that a row is a few vector instructions (a 64-bit
/// product per pixel would double the time of hashing the rows). Each half
/// takes a pixel by a bijection of itself, so one pixel's change always
/// changes both; the rotation brings the well-mixed high bits of the
/// product down to where the next pixel lands.
struct Lanes([u32; TILE as usize], [u32; TILE as usize]);

impl Default for Lanes {
    fn default() -> Self {
        Self([0x243f_6a88; TILE as usize], [0x85a3_08d3; TILE as usize])
    }
}

impl Lanes {
    /// The next row of the tile's pixels.
    fn add(&mut self, row: &[u8]) {
        for ((lo, hi), px) in self.0.iter_mut().zip(&mut self.1).zip(row.as_chunks::<4>().0) {
            let px = u32::from_le_bytes(*px);
            *lo = (*lo ^ px).wrapping_mul(0x9e37_79b1).rotate_left(15);
            *hi = (*hi ^ px).wrapping_mul(0x85eb_ca77).rotate_left(13);
        }
    }

    fn put(&self, columns: &mut [u64]) {
        for ((h, lo), hi) in columns.iter_mut().zip(self.0).zip(self.1) {
            *h = (u64::from(hi) << 32) | u64::from(lo);
        }
    }
}

/// A window's hashes both ways: [`Segments`] of its rows, for what changed
/// and vertical moves, and of its columns, for sideways moves.
#[derive(Clone, Debug)]
pub(crate) struct Hashes {
    pub rows: Segments,
    pub columns: Segments,
}

impl Hashes {
    /// Columns only when `sideways`: they cost hashing time. Without, they
    /// are an empty grid that hashing and taking pass by.
    pub fn new(width: u32, height: u32, sideways: bool) -> Self {
        let columns = if sideways { Segments::turned(width, height) } else { Segments::turned(0, 0) };
        Self { rows: Segments::new(width, height), columns }
    }

    pub fn hash_damaged(&mut self, frame: &Frame, damaged: &[bool], threads: usize) {
        self.rows.hash_damaged(frame, damaged, threads, &mut self.columns);
    }

    pub fn take_tile(&mut self, other: &Hashes, col: u32, row: u32) {
        self.rows.take_tile(&other.rows, col, row);
        self.columns.take_tile(&other.columns, col, row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_of(rows: &[u8], width: u32) -> Vec<u8> {
        rows.iter().flat_map(|&v| std::iter::repeat_n(v, width as usize * 4)).collect()
    }

    #[test]
    fn shifting_moves_row_hashes_without_trampling_them() {
        let (w, h) = (70, 5);
        let px = frame_of(&[1, 2, 3, 4, 5], w);
        let frame = Frame::new(w, h, w as usize * 4, false, &px).unwrap();
        let mut segs = Segments::new(w, h);
        assert_eq!(segs.cols, 2);
        segs.hash_tile(&frame, 0, 0);
        segs.hash_tile(&frame, 1, 0);
        let before: Vec<_> = (0..h).map(|y| segs.get(1, y)).collect();
        segs.shift(0..2, 2..5, 2);
        assert_eq!((2..5).map(|y| segs.get(1, y)).collect::<Vec<_>>(), before[0..3]);
        let mut up = Segments::new(w, h);
        up.hash_tile(&frame, 0, 0);
        let before: Vec<_> = (0..h).map(|y| up.get(0, y)).collect();
        up.shift(0..1, 0..3, -2);
        assert_eq!((0..3).map(|y| up.get(0, y)).collect::<Vec<_>>(), before[2..5]);
    }

    #[test]
    fn a_row_key_depends_on_every_column() {
        let mut a = Segments::new(128, 1);
        let b = a.clone();
        a.hashes[1] = 7;
        assert_ne!(a.key(0, 0..2), b.key(0, 0..2));
        assert_eq!(a.key(0, 0..1), b.key(0, 0..1));
    }
}
