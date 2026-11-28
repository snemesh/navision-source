// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Thumbnails of pictures (the composer's chips, the transcript's
//! galleries: the user's pictures, a task's shots): decoded and scaled down (`decode`) off the window's thread
//! and kept in a small cache that drops the least recently drawn
//! ([`Lazy`]). Drawing asks for a picture at the size it shows it; until it
//! is ready the caller draws a placeholder, and the worker wakes the window
//! when it is.

mod decode;
mod tile;

use crate::lazy::Lazy;
use nova_app::{Bitmap, Waker};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Thumbnails kept at most, and their pixels' bytes at most.
///
/// - Why: the transcript's tiles are big (`transcript::shots`: 354 × 221
///   logical px, 708 × 442 × 4 ≈ 1.25 MB at scale 2, 2.8 MB at 3); a screen
///   shows four to six of them, and scrolling back and forth should not
///   decode them again.
/// - What it cuts: the least recently drawn, decoded again off this
///   thread when they come back into view (a placeholder meanwhile).
/// - Under load: 48 MB is about 38 big tiles at scale 2, 17 at scale 3.
const CAPACITY: usize = 64;
const MAX_BYTES: usize = 48 << 20;

/// A picture at a size in pixels, fitted into it or as a tile with
/// corners that round in pixels (0: fitted).
type Key = (PathBuf, u32, u32);

/// What there is to draw for a picture.
#[derive(Debug, Clone, PartialEq)]
pub enum Thumb {
    /// Being decoded: a placeholder.
    Loading,
    Ready(Bitmap),
    /// No thumbnail (not a picture we decode, unreadable): the glyph.
    Failed,
}

pub struct Thumbs {
    /// Pixels per logical px of the window.
    scale: f64,
    /// A thumbnail made, or none for that picture.
    made: Lazy<Key, Option<Bitmap>>,
}

impl Thumbs {
    pub fn new(wake: Waker) -> Self {
        let bytes = |b: &Option<Bitmap>| b.as_ref().map_or(0, |b| b.rgba.len());
        let made = Lazy::new("nova-brain-thumbs", CAPACITY, MAX_BYTES, bytes, Arc::new(make), wake);
        Self { scale: 1.0, made }
    }

    /// The window's scale this frame: thumbnails are made for its pixels.
    pub fn set_scale(&mut self, scale: f64) {
        self.scale = scale.max(1.0);
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The picture at `path` for a square of `side` logical px: ready,
    /// being made (asked for now if it was not), or none.
    pub fn get(&mut self, path: &Path, side: f32) -> Thumb {
        let key = (path.to_path_buf(), (side as f64 * self.scale).ceil() as u32, 0);
        self.made(key)
    }

    /// The picture at `path` as a tile of the composer: its middle as a
    /// square `side` logical px wide with corners `radius` px round.
    pub fn tile(&mut self, path: &Path, side: f32, radius: f32) -> Thumb {
        let px = |v: f32| (v as f64 * self.scale).ceil() as u32;
        let key = (path.to_path_buf(), px(side), px(radius).max(1));
        self.made(key)
    }

    fn made(&mut self, key: Key) -> Thumb {
        match self.made.get(&key) {
            None => Thumb::Loading,
            Some(made) => made.map_or(Thumb::Failed, Thumb::Ready),
        }
    }

    /// Take in the thumbnails made since. True when one came.
    pub fn pump(&mut self) -> bool {
        self.made.pump()
    }
}

/// A thumbnail decoded on the worker, or none.
fn make((path, side, radius): &Key) -> Option<Bitmap> {
    let small = if *radius == 0 { decode::thumbnail(path, *side) } else { tile::tile(path, *side, *radius) };
    let small = small.map_err(|err| tracing::debug!(path = %path.display(), %err, "no thumbnail")).ok()?;
    Some(Bitmap::new(small.width, small.height, small.rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its pictures taken in, once the worker's jobs (counted by `wake`) are done.
    fn settle(t: &mut Thumbs, wake: &nova_app::Waker) {
        nova_app::prints::rest(wake);
        t.pump();
    }

    #[test]
    fn thumbnails_come_from_the_worker_and_the_cache_stays_bounded() {
        let dir = std::env::temp_dir().join(format!("nova-brain-thumbs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a.png");
        std::fs::write(&png, decode::tests::png_of(300, 200, [10, 20, 30, 255])).unwrap();
        let text = dir.join("notes.txt");
        std::fs::write(&text, "hello").unwrap();
        let wake = nova_app::prints::waker();
        let mut t = Thumbs::new(wake.clone());
        t.set_scale(2.0);
        assert_eq!(t.get(&png, 20.0), Thumb::Loading);
        assert_eq!(t.get(&png, 20.0), Thumb::Loading, "asked once");
        assert_eq!(t.get(&text, 20.0), Thumb::Loading);
        settle(&mut t, &wake);
        let Thumb::Ready(b) = t.get(&png, 20.0) else { panic!("ready") };
        assert_eq!((b.width, b.height), (40, 27), "for the window's pixels");
        assert_eq!(t.get(&text, 20.0), Thumb::Failed, "not a picture: the glyph, and no second try");
        assert_eq!(t.tile(&png, 20.0, 4.0), Thumb::Loading, "a tile is a picture of its own");
        settle(&mut t, &wake);
        let Thumb::Ready(b) = t.tile(&png, 20.0, 4.0) else { panic!("tile ready") };
        assert_eq!((b.width, b.height), (40, 40), "square, for the window's pixels");
        assert!(!t.made.running(), "the worker is gone when there is nothing to do");
        // Many pictures: the least recently drawn go.
        for i in 0..CAPACITY + 10 {
            t.get(&png, 20.0 + i as f32);
            settle(&mut t, &wake);
        }
        assert!(t.made.len() <= CAPACITY);
        assert!(t.made.peek(&(png.clone(), 40, 0)).is_none(), "the first one was drawn least recently");
        let _ = std::fs::remove_dir_all(dir);
    }

}
