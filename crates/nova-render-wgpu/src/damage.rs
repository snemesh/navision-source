// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What changed between two frames, as rectangles of the canvas: the frame
//! draws only there, and a frame where nothing changed draws nothing.
//!
//! Each thing drawn is remembered with what it looked like, how faded and
//! cut it was and where it landed ([`Seen`]). The two lists are compared as
//! the wire's delta compares scenes (`nova-remote-protocol` `scene::diff`):
//! what they share at the start and at the end is kept; of the middle, a
//! changed thing damages where it was and where it is.

use crate::geom::Px;
use nova_paint::{Prim, WallpaperLook};

/// What a thing drawn was, beyond where it landed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Key {
    Prim(Prim),
    /// Text effect is drawing state, independent of metrics and geometry.
    Text(Prim, f32),
    /// The desktop's wallpaper, its drift phase and whether it has dust.
    Wall(WallpaperLook, f32, bool),
    /// A twinkling star: its cell and how bright it is.
    Star((i32, i32), f32),
    /// Another program's pixels: whose, the serial of their last change,
    /// and the circle that cuts them.
    Surface(u64, u64, Option<crate::TabMask>),
    /// The voice orb: the prim, and the serial of its picture (a new one
    /// comes from its thread while the prim stays the same).
    Orb(Prim, u64),
}

/// One thing drawn in a frame.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Seen {
    pub key: Key,
    pub alpha: f32,
    pub clip: Option<Px>,
    /// Every pixel it may touch, physical px.
    pub bounds: Px,
}

impl Seen {
    /// The pixels it shows: its bounds inside its clip.
    fn shows(&self) -> Option<Px> {
        match self.clip {
            Some(c) => self.bounds.intersect(c),
            None => (!self.bounds.is_empty()).then_some(self.bounds),
        }
    }
}

/// The most rectangles a frame's damage is kept in. Every rectangle draws
/// again each thing over it with a scissor of its own, so many small ones
/// cost draws; past this they become the one rectangle around them all.
/// A frame of the shell changes a few things at once (a button lit, a
/// clock ticking, a toast coming in), well within it.
const MAX_RECTS: usize = 8;

/// Where the canvas changed from `old` to `new`.
pub(crate) fn between(old: &[Seen], new: &[Seen]) -> Vec<Px> {
    let front = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - front;
    let back = old.iter().rev().zip(new.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
    let (was, is) = (&old[front..old.len() - back], &new[front..new.len() - back]);
    let mut out = Vec::new();
    if was.len() == is.len() {
        for (a, b) in was.iter().zip(is).filter(|(a, b)| a != b) {
            out.extend(a.shows());
            out.extend(b.shows());
        }
    } else {
        out.extend(was.iter().chain(is).filter_map(Seen::shows));
    }
    out
}

/// `rects` inside `canvas`, those that overlap joined; more than
/// [`MAX_RECTS`] become the one around them all.
pub(crate) fn merge(rects: impl IntoIterator<Item = Px>, canvas: Px) -> Vec<Px> {
    let mut out: Vec<Px> = Vec::new();
    for r in rects.into_iter().filter_map(|r| r.intersect(canvas)) {
        let mut r = r;
        // Joining may make it overlap ones it did not before.
        while let Some(i) = out.iter().position(|o| o.overlaps(r)) {
            r = r.union(out.swap_remove(i));
        }
        out.push(r);
    }
    if out.len() > MAX_RECTS {
        let all = out.iter().fold(Px::default(), |a, r| a.union(*r));
        return vec![all];
    }
    out
}

/// `damage` grown by every one of `areas` it touches, until none more does:
/// glass whose area is touched is made again from what is under it, so all
/// of its area must be drawn again first.
pub(crate) fn spread(mut damage: Vec<Px>, areas: &[Px], canvas: Px) -> Vec<Px> {
    let mut taken = vec![false; areas.len()];
    loop {
        let mut grew = false;
        for (i, a) in areas.iter().enumerate() {
            if !taken[i] && damage.iter().any(|d| d.overlaps(*a)) {
                taken[i] = true;
                damage.push(*a);
                grew = true;
            }
        }
        if !grew {
            return merge(damage, canvas);
        }
        damage = merge(damage, canvas);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::Prim;

    fn seen(n: f32, bounds: Px) -> Seen {
        Seen { key: Key::Prim(Prim::Opacity(n)), alpha: 1.0, clip: None, bounds }
    }

    const CANVAS: Px = Px::new(0, 0, 1000, 1000);

    #[test]
    fn nothing_changed_nothing_drawn() {
        let a = vec![seen(1.0, Px::new(0, 0, 10, 10)), seen(2.0, Px::new(20, 0, 10, 10))];
        assert!(between(&a, &a).is_empty());
    }

    #[test]
    fn a_changed_thing_damages_where_it_was_and_is() {
        let a = vec![seen(1.0, Px::new(0, 0, 10, 10)), seen(2.0, Px::new(20, 0, 10, 10)), seen(3.0, Px::new(40, 0, 10, 10))];
        let mut b = a.clone();
        b[1] = seen(2.0, Px::new(25, 5, 10, 10));
        assert_eq!(between(&a, &b), vec![Px::new(20, 0, 10, 10), Px::new(25, 5, 10, 10)]);
    }

    #[test]
    fn one_thing_coming_in_damages_only_it() {
        let a = vec![seen(1.0, Px::new(0, 0, 10, 10)), seen(3.0, Px::new(40, 0, 10, 10))];
        let mut b = a.clone();
        b.insert(1, seen(2.0, Px::new(20, 0, 10, 10)));
        assert_eq!(between(&a, &b), vec![Px::new(20, 0, 10, 10)]);
        assert_eq!(between(&b, &a), vec![Px::new(20, 0, 10, 10)], "and going away");
    }

    #[test]
    fn a_cut_thing_damages_only_what_shows() {
        let mut a = seen(1.0, Px::new(0, 0, 100, 100));
        a.clip = Some(Px::new(0, 50, 100, 20));
        let b = Seen { alpha: 0.5, ..a.clone() };
        assert_eq!(between(&[a], &[b]), vec![Px::new(0, 50, 100, 20); 2]);
    }

    #[test]
    fn overlapping_damage_joins_and_many_become_one() {
        assert_eq!(merge([Px::new(0, 0, 10, 10), Px::new(5, 5, 10, 10), Px::new(50, 50, 5, 5)], CANVAS), vec![Px::new(0, 0, 15, 15), Px::new(50, 50, 5, 5)]);
        let many = (0..20).map(|i| Px::new(i * 20, 0, 5, 5));
        assert_eq!(merge(many, CANVAS), vec![Px::new(0, 0, 385, 5)]);
        assert_eq!(merge([Px::new(-10, -10, 20, 20)], CANVAS), vec![Px::new(0, 0, 10, 10)], "only the canvas");
    }

    #[test]
    fn damage_under_glass_takes_all_of_its_area() {
        let glass = [Px::new(100, 100, 200, 100), Px::new(250, 150, 100, 100)];
        assert_eq!(spread(vec![Px::new(110, 110, 5, 5)], &glass, CANVAS), vec![Px::new(100, 100, 250, 150)], "and the glass its area touches");
        assert_eq!(spread(vec![Px::new(0, 0, 5, 5)], &glass, CANVAS), vec![Px::new(0, 0, 5, 5)], "glass far away stays");
    }
}
