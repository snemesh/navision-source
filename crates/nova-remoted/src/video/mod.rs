// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Video regions (docs/REMOTE.md, «Видео-области»): a part of a pixel window that
//! changes like a film goes as JPEG and is drawn again without loss once it
//! stands still, as TurboVNC does. [`detect`] finds such a part from what
//! the tile encoder made of each commit; [`jpeg`] encodes it, [`h264`] does
//! for a client that decodes H.264 (У3).

pub mod detect;
pub mod h264;
pub mod jpeg;

use crate::pace::Path;
use detect::{Change, TILE};
use nova_remote_protocol::surface::{Rect, Tile, BATCH_BYTES};
use xxhash_rust::xxh3::Xxh3;

/// The bytes a strip's JPEG is taken to take at most, per pixel (half of
/// its raw BGRA): strips are cut so that one fits a batch.
const BUDGET_PER_PIXEL: u64 = 2;

/// The most a region's JPEG quality changes from one frame to the next
/// (T62b (3): a step a frame, as TurboVNC, no search).
pub const QUALITY_STEP: u8 = 5;

/// The bytes one frame of a window's pixels may take on `path` with
/// `frames` frames in flight: the congestion window shared by the frames
/// in flight. A path with no window yet counts as
/// [`crate::pace::FLOOR`].
pub fn frame_budget(path: Path, frames: u32) -> u64 {
    let window = if path.cwnd == 0 { crate::pace::FLOOR } else { path.cwnd };
    (window / u64::from(frames.max(1))).max(1)
}

/// The quality of a region's next JPEG, one step at most from `last`:
/// down when its last JPEG (`bytes`) was over the frame's `budget`, up when
/// it was under a quarter of it, within
/// [`jpeg::MIN_QUALITY`]..=[`jpeg::MAX_QUALITY`].
pub fn next_quality(last: u8, bytes: u64, budget: u64) -> u8 {
    let last = last.clamp(jpeg::MIN_QUALITY, jpeg::MAX_QUALITY);
    let next = if bytes > budget {
        last.saturating_sub(QUALITY_STEP)
    } else if bytes < budget / 4 {
        last.saturating_add(QUALITY_STEP)
    } else {
        last
    };
    next.clamp(jpeg::MIN_QUALITY, jpeg::MAX_QUALITY)
}

/// Whether `a` and `b` share a pixel.
pub fn crosses(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// The parts of `d` outside `r`: the damage the tile encoder still gets
/// while `r` goes as JPEG.
pub fn outside(d: Rect, r: Rect) -> Vec<Rect> {
    if !crosses(&d, &r) {
        return vec![d];
    }
    let (top, bottom) = (r.y.max(d.y), (r.y + r.h).min(d.y + d.h));
    let (left, right) = (r.x.max(d.x), (r.x + r.w).min(d.x + d.w));
    let parts = [
        Rect::new(d.x, d.y, d.w, top - d.y),
        Rect::new(d.x, bottom, d.w, d.y + d.h - bottom),
        Rect::new(d.x, top, left - d.x, bottom - top),
        Rect::new(right, top, d.x + d.w - right, bottom - top),
    ];
    parts.into_iter().filter(|p| p.area() > 0).collect()
}

/// The grid tiles `rect` covers, as (column, row).
fn tiles(rect: Rect) -> impl Iterator<Item = (u32, u32)> {
    let cols = rect.x / TILE..(rect.x + rect.w).div_ceil(TILE);
    (rect.y / TILE..(rect.y + rect.h).div_ceil(TILE)).flat_map(move |row| cols.clone().map(move |col| (col, row)))
}

/// Whether grid tile (`col`, `row`) is in some rectangle of `damage`.
fn damaged(col: u32, row: u32, damage: &[Rect]) -> bool {
    let tile = Rect::new(col * TILE, row * TILE, TILE, TILE);
    damage.iter().any(|d| crosses(&tile, d))
}

/// What a commit's lossless tiles changed, for the detector: each tile the
/// program's `damage` reached, with its share of the bytes after zstd (a
/// run of tiles shares its bytes evenly, a solid or moved tile has none);
/// and where the encoder found scrolling: each `Moved`'s place.
pub fn changes(made: &[Tile], damage: &[Rect]) -> (Vec<Change>, Vec<Rect>) {
    let (mut out, mut moved) = (Vec::new(), Vec::new());
    for tile in made {
        let bytes = match tile {
            Tile::Pixels { data, .. } => data.len(),
            Tile::Moved { rect, .. } => {
                moved.push(*rect);
                0
            }
            Tile::Solid { .. } | Tile::Jpeg { .. } | Tile::H264 { .. } => 0,
        };
        let covered: Vec<(u32, u32)> = tiles(tile.rect()).collect();
        let share = u32::try_from(bytes / covered.len().max(1)).unwrap_or(u32::MAX);
        out.extend(covered.into_iter().filter(|&(col, row)| damaged(col, row, damage)).map(|(col, row)| Change { col, row, bytes: share }));
    }
    (out, moved)
}

/// The bytes a changed tile of a region that goes as JPEG is given to the
/// detector with: dense, as a film's (nothing was compressed to count them).
const DENSE: u32 = (detect::MIN_BYTES_PER_PIXEL * (TILE * TILE) as f64) as u32 + 1;

/// What a region was as its last JPEG had it, to find the tiles a commit
/// changed in it (T62b (2)): a hash a grid tile of the region's pixels in
/// it, not a copy of the region (T62c (3)).
pub struct Seen {
    rect: Rect,
    /// A hash a grid tile of `rect`, in the order of [`tiles`].
    hashes: Vec<u64>,
}

impl Seen {
    /// The bytes this check of a region holds, itself and on the heap
    /// (T62c (3): a hash a tile, not a copy of the region).
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.hashes.capacity() * std::mem::size_of::<u64>()
    }
}

/// The tiles of `rect` of the BGRA rows `pixels` that differ from `seen`
/// (all of them when `seen` is of another rectangle or none), as changes
/// for the detector; `seen` takes them. Rows out of `pixels` change nothing.
pub fn changed_tiles(pixels: &[u8], stride: usize, rect: Rect, seen: &mut Option<Box<Seen>>) -> Vec<Change> {
    let right = (rect.x as usize + rect.w as usize) * 4;
    let bottom = rect.y as usize + rect.h as usize;
    if rect.w == 0 || rect.h == 0 || right > stride || (bottom - 1) * stride + right > pixels.len() {
        return Vec::new();
    }
    let all = !seen.as_ref().is_some_and(|s| s.rect == rect);
    let check = seen.get_or_insert_with(|| Box::new(Seen { rect, hashes: Vec::new() }));
    if all {
        **check = Seen { rect, hashes: vec![0; tiles(rect).count()] };
    }
    let mut out = Vec::new();
    for ((col, trow), last) in tiles(rect).zip(check.hashes.iter_mut()) {
        let x0 = (col * TILE).max(rect.x);
        let x1 = ((col + 1) * TILE).min(rect.x + rect.w);
        let y0 = (trow * TILE).max(rect.y);
        let y1 = ((trow + 1) * TILE).min(rect.y + rect.h);
        let len = (x1 - x0) as usize * 4;
        let mut hasher = Xxh3::new();
        for y in y0..y1 {
            hasher.update(&pixels[y as usize * stride + x0 as usize * 4..][..len]);
        }
        let hash = hasher.digest();
        if all || hash != *last {
            *last = hash;
            out.push(Change { col, row: trow, bytes: DENSE });
        }
    }
    out
}

/// `rect` cut into strips to be encoded side by side: one a thread, of
/// whole tile rows, unless that would not fit a strip's JPEG in a batch;
/// then more strips, of rows of 16 (a JPEG block), than threads.
fn strips(rect: Rect, threads: usize) -> Vec<Rect> {
    let per = rect.h.div_ceil(threads.max(1) as u32).next_multiple_of(TILE);
    let most = (BATCH_BYTES as u64 / BUDGET_PER_PIXEL / u64::from(rect.w.max(1))) as u32 / 16 * 16;
    let step = per.min(most).max(16);
    (0..rect.h.div_ceil(step)).map(|k| Rect::new(rect.x, rect.y + k * step, rect.w, step.min(rect.h - k * step))).collect()
}

/// The JPEG tiles of `rect` of the BGRA rows `pixels`, made by `encode` on
/// up to `threads` threads at once (strips over that wait for a wave of
/// their own); an error when it erred or panicked on a strip.
pub fn encode_region(encode: jpeg::Encode, pixels: &[u8], stride: usize, rect: Rect, threads: usize, quality: u8) -> Result<Vec<Tile>, String> {
    let strips = strips(rect, threads);
    let mut tiles = Vec::with_capacity(strips.len());
    for wave in strips.chunks(threads.max(1)) {
        tiles.extend(encode_wave(encode, pixels, stride, wave, quality)?);
    }
    Ok(tiles)
}

/// `strips` encoded at once, a thread each.
fn encode_wave(encode: jpeg::Encode, pixels: &[u8], stride: usize, strips: &[Rect], quality: u8) -> Result<Vec<Tile>, String> {
    std::thread::scope(|s| {
        let parts: Vec<_> = strips
            .iter()
            .map(|&strip| {
                let work = move || nova_panic::catch(|| encode(pixels, stride, strip, quality));
                (strip, std::thread::Builder::new().name("remote-jpeg".into()).spawn_scoped(s, work))
            })
            .collect();
        parts
            .into_iter()
            .map(|(strip, part)| match part.map_err(|e| format!("no thread for the JPEG of {strip:?}: {e}"))?.join() {
                Ok(Some(Ok(data))) => Ok(Tile::Jpeg { rect: strip, quality, data }),
                Ok(Some(Err(err))) => Err(err),
                Ok(None) | Err(_) => Err(format!("the JPEG encoder panicked on {strip:?}")),
            })
            .collect()
    })
}

#[cfg(test)]
#[allow(clippy::assertions_on_constants, reason = "the tests check QUALITY_STEP's range as a plain assert")]
mod t62b;
#[cfg(test)]
mod t62c;
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Mutex};

    static AT_ONCE: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);
    /// Told when a strip other than the first starts encoding.
    static STARTED: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);
    static FIRST: Mutex<Option<mpsc::Receiver<()>>> = Mutex::new(None);

    /// An encoder that counts how many run at once: the first strip waits
    /// for another to start beside it, which only one run on more threads
    /// than its budget does; on its budget the wait ends by its safeguard.
    fn counting(_: &[u8], _: usize, rect: Rect, _: u8) -> Result<Vec<u8>, String> {
        let now = AT_ONCE.fetch_add(1, Ordering::SeqCst) + 1;
        MOST.fetch_max(now, Ordering::SeqCst);
        if rect.y == 0 {
            if let Some(rx) = FIRST.lock().unwrap().take() {
                let _ = rx.recv_timeout(std::time::Duration::from_millis(500));
            }
        } else if let Some(tx) = STARTED.lock().unwrap().as_ref() {
            let _ = tx.send(());
        }
        MOST.fetch_max(AT_ONCE.load(Ordering::SeqCst), Ordering::SeqCst);
        AT_ONCE.fetch_sub(1, Ordering::SeqCst);
        Ok(vec![])
    }

    /// A 4K region on a machine whose budget is one encoder thread: more
    /// strips than threads (each strip's JPEG fits a batch), still one at a time.
    #[test]
    fn a_region_is_encoded_on_at_most_its_threads() {
        let rect = Rect::new(0, 0, 3840, 2160);
        assert!(strips(rect, 1).len() > 1, "the harness: a 4K strip's JPEG does not fit a batch");
        let pixels = vec![0u8; 3840 * 2160 * 4];
        let (tx, rx) = mpsc::channel();
        (*STARTED.lock().unwrap(), *FIRST.lock().unwrap()) = (Some(tx), Some(rx));
        let tiles = encode_region(counting, &pixels, 3840 * 4, rect, 1, 80).unwrap();
        assert_eq!(tiles.len(), strips(rect, 1).len(), "every strip encoded");
        assert_eq!(MOST.load(Ordering::SeqCst), 1, "encoders at once for a budget of one thread");
        let rows: u32 = tiles.iter().map(|t| match t { Tile::Jpeg { rect, .. } => rect.h, _ => 0 }).sum();
        assert_eq!(rows, 2160, "the strips cover the region");
    }
}
