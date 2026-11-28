// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a scene is cut into what moves and the flat layer under it: the
//! lowest element that moves — new in this frame, or changed in this frame
//! and the one before — and everything over it stay elements of their own;
//! everything under it goes into the flat layer. An element that changed
//! once (a terminal's cursor blinking, a clock's minute) stays in the
//! layer, which draws it again where it changed. What moved goes back into
//! the layer only once it lay still a while ([`CALM`]), and then a
//! screen's worth of it a frame ([`Split::next`]): each element that
//! crosses the cut is drawn again into the layer where it is, and taking
//! all of a desk back at once made that frame the dearest of the
//! animation (`docs/FRAME-PACING.md` 5z).

use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    utils::{Physical, Rectangle},
};
use std::collections::HashMap;

/// Frames a scene must lie still before what moved in it goes back into
/// the flat layer: 100 ms at 120 Hz. A pause between two key presses or
/// two steps of a spring keeps the cut where it is; one after an animation
/// lets the layer take it all again.
const CALM: u32 = 12;
/// The fewest elements a flat layer holds. One is enough: a layer of the
/// wallpaper alone costs what the wallpaper did, and it keeps the layer —
/// one element to the frame's damage tracker — while windows come and go
/// over it, instead of every element under them coming back new (all of
/// the screen drawn again) each time the cut drops to nothing.
const MIN_FLAT: usize = 1;

/// What an element is drawn as: its content, place and opacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub commit: CommitCounter,
    pub geometry: Rectangle<i32, Physical>,
    pub alpha: u32,
}

/// The cut of one output's scenes, frame after frame.
#[derive(Default)]
pub struct Split {
    /// Each element of the last scene: its key, and whether it changed then.
    seen: HashMap<Id, (Key, bool)>,
    /// Elements at the bottom of the last scene in the flat layer.
    flat: usize,
    /// Frames the cut could have gone up for.
    calm: u32,
}

/// The pixels of `key`'s place.
fn area(key: &Key) -> u64 {
    key.geometry.size.w.max(0) as u64 * key.geometry.size.h.max(0) as u64
}

impl Split {
    /// How many elements at the bottom of the scene `elements` (first =
    /// topmost) go into the flat layer; 0: none. Once the calm is over the
    /// cut goes up by elements whose places add up to `screen` pixels a
    /// frame (one at least): a frame redraws no more into the layer than
    /// one frame of the whole output costs, which any frame may, and a
    /// desk of a few windows is taken back in a few frames.
    pub fn next(&mut self, elements: &[(Id, Key)], screen: u64) -> usize {
        let n = elements.len();
        let mut lowest = None;
        let mut seen = HashMap::with_capacity(n);
        for (i, (id, key)) in elements.iter().enumerate() {
            let (moves, changed) = match self.seen.get(id) {
                None => (true, true),
                Some((was, before)) => {
                    let changed = was != key;
                    (changed && *before, changed)
                }
            };
            if moves {
                lowest = Some(i);
            }
            seen.insert(id.clone(), (*key, changed));
        }
        self.seen = seen;
        let room = lowest.map_or(n, |m| n - m - 1);
        let flat = self.flat.min(n);
        self.flat = match () {
            _ if room < flat => {
                self.calm = 0;
                room
            }
            _ if room > flat => {
                self.calm = (self.calm + 1).min(CALM);
                if self.calm < CALM {
                    flat
                } else {
                    // Up from the cut, bottom first, a screen's worth.
                    let (mut up, mut drawn) = (flat, 0);
                    while up < room && (up == flat || drawn + area(&elements[n - up - 1].1) <= screen) {
                        drawn += area(&elements[n - up - 1].1);
                        up += 1;
                    }
                    if up == room {
                        self.calm = 0;
                    }
                    up
                }
            }
            _ => {
                self.calm = 0;
                flat
            }
        };
        if self.flat < MIN_FLAT {
            0
        } else {
            self.flat
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen the whole scene fits in at once.
    const ALL: u64 = u64::MAX;

    fn key(commit: u8, x: i32) -> Key {
        let mut c = CommitCounter::default();
        for _ in 0..commit {
            c.increment();
        }
        Key { commit: c, geometry: Rectangle::new((x, 0).into(), (100, 100).into()), alpha: 1f32.to_bits() }
    }

    /// A desk: a dock, a window over another, the wallpaper (first = topmost).
    fn desk(ids: &[Id], window_at: i32, commit: u8) -> Vec<(Id, Key)> {
        vec![(ids[0].clone(), key(0, 0)), (ids[1].clone(), key(commit, window_at)), (ids[2].clone(), key(0, 200)), (ids[3].clone(), key(0, 300)), (ids[4].clone(), key(0, 0))]
    }

    #[test]
    fn what_lies_still_under_what_moves_goes_flat_and_comes_back_after_a_calm() {
        let ids: Vec<Id> = (0..5).map(|_| Id::new()).collect();
        let mut s = Split::default();
        assert_eq!(s.next(&desk(&ids, 0, 0), ALL), 0, "all new: nothing lies still yet");
        for _ in 0..CALM - 1 {
            assert_eq!(s.next(&desk(&ids, 0, 0), ALL), 0, "still within the calm");
        }
        assert_eq!(s.next(&desk(&ids, 0, 0), ALL), 5, "a still scene goes flat whole");
        // The window over the others starts to move: moved once, it stays flat.
        assert_eq!(s.next(&desk(&ids, 10, 0), ALL), 5);
        // Moved again: it and the dock over it are elements, the three under it flat.
        assert_eq!(s.next(&desk(&ids, 20, 0), ALL), 3);
        assert_eq!(s.next(&desk(&ids, 30, 0), ALL), 3);
        // It stops: the cut stays for the calm, then the layer takes it back.
        for _ in 0..CALM - 1 {
            assert_eq!(s.next(&desk(&ids, 30, 0), ALL), 3);
        }
        assert_eq!(s.next(&desk(&ids, 30, 0), ALL), 5);
    }

    #[test]
    fn a_change_now_and_then_stays_in_the_layer_and_too_little_is_not_cut() {
        let ids: Vec<Id> = (0..5).map(|_| Id::new()).collect();
        let mut s = Split::default();
        for _ in 0..=CALM {
            s.next(&desk(&ids, 0, 0), ALL);
        }
        // A terminal's cursor blinks: one commit, then nothing for a while.
        assert_eq!(s.next(&desk(&ids, 0, 1), ALL), 5);
        assert_eq!(s.next(&desk(&ids, 0, 1), ALL), 5);
        // Its app draws every frame: from the second commit on, it moves.
        assert_eq!(s.next(&desk(&ids, 0, 2), ALL), 5);
        assert_eq!(s.next(&desk(&ids, 0, 3), ALL), 3);
        // The wallpaper itself moves: nothing under it to flatten.
        let mut wall = desk(&ids, 0, 3);
        for x in [1, 2] {
            wall[4].1 = key(0, x);
            s.next(&wall, ALL);
        }
        assert_eq!(s.next(&{ wall[4].1 = key(0, 3); wall }, ALL), 0);
    }

    #[test]
    fn the_layer_takes_a_screen_s_worth_back_a_frame() {
        let ids: Vec<Id> = (0..5).map(|_| Id::new()).collect();
        let mut s = Split::default();
        // Each element is 100 × 100: a «screen» of 25 000 px takes two a frame.
        let screen = 25_000;
        for _ in 0..CALM {
            assert_eq!(s.next(&desk(&ids, 0, 0), screen), 0, "new, then the calm");
        }
        assert_eq!(s.next(&desk(&ids, 0, 0), screen), 2, "the wallpaper and the window over it");
        assert_eq!(s.next(&desk(&ids, 0, 0), screen), 4, "the next two, with no calm again");
        assert_eq!(s.next(&desk(&ids, 0, 0), screen), 5, "and the last");
        // Too small a screen for any one: still one a frame.
        let mut tiny = Split::default();
        for _ in 0..=CALM {
            tiny.next(&desk(&ids, 0, 0), 1);
        }
        assert_eq!(tiny.next(&desk(&ids, 0, 0), 1), 2);
        // Something low starts to move while the cut goes up: it comes down at once.
        let mut s = Split::default();
        for _ in 0..=CALM {
            s.next(&desk(&ids, 0, 0), screen);
        }
        let mut moved = desk(&ids, 0, 0);
        moved[3].1 = key(0, 310);
        assert_eq!(s.next(&moved, screen), 4, "moved once: it may stay");
        moved[3].1 = key(0, 320);
        assert_eq!(s.next(&moved, screen), 1, "moving: only the wallpaper under it");
    }
}
