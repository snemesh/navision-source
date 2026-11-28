// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pixels an app made itself (a screenshot, a layer of marks): drawn by
//! the renderer as they are, fitted to a rectangle.

use std::{
    fmt,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

/// Premultiplied RGBA rows, shared and never changed: new pixels are a new
/// bitmap. Two bitmaps are equal when they are the same one, so comparing
/// frames never compares pixels.
#[derive(Clone)]
pub struct Bitmap {
    id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

static NEXT: AtomicU64 = AtomicU64::new(1);

impl Bitmap {
    /// `rgba` must hold `width` × `height` pixels.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        assert_eq!(rgba.len(), width as usize * height as usize * 4, "a bitmap's pixels and its size disagree");
        Self { id: NEXT.fetch_add(1, Ordering::Relaxed), width, height, rgba: Arc::new(rgba) }
    }

    /// A bitmap of pixels someone else holds too (a cache of thumbnails):
    /// not copied. They must not change while it lives, as with [`Self::new`].
    pub fn shared(width: u32, height: u32, rgba: Arc<Vec<u8>>) -> Self {
        assert_eq!(rgba.len(), width as usize * height as usize * 4, "a bitmap's pixels and its size disagree");
        Self { id: NEXT.fetch_add(1, Ordering::Relaxed), width, height, rgba }
    }

    /// Which pixels these are: the renderer keeps their texture by it.
    pub fn id(&self) -> u64 {
        self.id
    }
}

impl PartialEq for Bitmap {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bitmap #{} {}×{}", self.id, self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmaps_are_equal_only_to_themselves() {
        let a = Bitmap::new(1, 1, vec![0; 4]);
        let b = Bitmap::new(1, 1, vec![0; 4]);
        assert_eq!(a, a.clone());
        assert_ne!(a, b, "the same pixels are still another bitmap");
    }
}
