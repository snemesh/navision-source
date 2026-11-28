// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When kept glass is held while what is under it changes: the shapes
//! under it only look different (a window lit by focus), or they move
//! with the glass (a desktop sliding with its windows). Either way the
//! glass shows what it showed, and is made again once the hold ends —
//! the way macOS keeps a material's blur through a system transition
//! instead of making it again each step.

use super::Sig;
use smithay::utils::{Physical, Point, Rectangle};

/// How far, physical px, a shape's edges may land from where the glass's
/// offset puts them and still count as moved along: each element of a
/// sliding desktop is snapped to whole pixels on its own, its place and
/// its size apart, so a window's far edge lands up to two pixels from
/// where its glass's offset puts it. Under glass that blurs, two pixels
/// do not show.
const SNAP_SLACK: i32 = 2;

/// What may change under glass while it keeps its backdrop
/// ([`super::Backdrop::hold`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hold {
    /// How shapes look: their fill, their shadows dissolving into others.
    pub looks: bool,
    /// Where shapes are, as long as each moved with the glass or stayed.
    pub moves: bool,
    /// How big, where and how opaque shapes and the glass itself are
    /// drawn, as long as as many shapes are under it: a window coming in
    /// grows from 94 % as it fades in, a closed one's picture shrinks.
    /// The glass shows what it was made of, fitted to where it is now.
    pub poses: bool,
}

/// How kept glass is held over `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// Not: made again if what is under it changed.
    No,
    /// As it was made, fitted to where the glass is now: its signature
    /// still tells what it was made from.
    Looks,
    /// Moved with the glass: it shows what it did where the glass is now,
    /// and is made again once the hold ends.
    Moved,
}

/// How glass made from `was` is held over `now`, under `hold`.
pub(super) fn held(hold: Hold, was: &Sig, now: &Sig) -> Held {
    if hold.looks && same_places(was, now) {
        return Held::Looks;
    }
    if hold.moves && moved_along(was, now) {
        return Held::Moved;
    }
    if hold.poses && was.style == now.style && shapes(was).count() == shapes(now).count() {
        return Held::Looks;
    }
    Held::No
}

/// The shapes under glass — what is under it but its looks — as (id,
/// place), bottom first.
fn shapes(s: &Sig) -> impl Iterator<Item = &super::Under> {
    s.under.iter().filter(|u| !u.4)
}

/// Whether `now` is the same glass over the same shapes where they were,
/// however they look: a frame lit up changes its fill, and its shadow
/// dissolves into a deeper one, while a window raised over the glass,
/// gone from under it or moved brings, takes or moves a shape.
fn same_places(was: &Sig, now: &Sig) -> bool {
    was.plan == now.plan && was.style == now.style && shapes(was).map(|u| (&u.0, u.2)).eq(shapes(now).map(|u| (&u.0, u.2)))
}

/// Whether `now` is the same glass moved by some offset over as many
/// shapes, each of them moved by that offset with it ([`SNAP_SLACK`]) or
/// left where it was (the wallpaper under a desktop that slides). Their
/// ids may change on the way: a plate faded with its desktop is made
/// anew, the same shape. A step of the slide under a pixel leaves the
/// glass where it was and its shapes a pixel off: held all the same.
/// Glass that moved while everything under it stood still lies over
/// something else now: not held (the dock made while it slid away, at
/// rest again when the desktops slide).
fn moved_along(was: &Sig, now: &Sig) -> bool {
    let d = now.plan.glass.loc - was.plan.glass.loc;
    let moved = |r: Rectangle<i32, Physical>| Rectangle::new(r.loc + d, r.size);
    let plan = super::plan::Plan { glass: moved(was.plan.glass), area: moved(was.plan.area), ..was.plan };
    let stayed = d == Point::from((0, 0));
    plan == now.plan
        && was.style == now.style
        && shapes(was).count() == shapes(now).count()
        && shapes(was).zip(shapes(now)).all(|(a, b)| b.2 == a.2 || near(b.2, moved(a.2)))
        && (stayed || shapes(was).zip(shapes(now)).any(|(a, b)| b.2 != a.2))
}

/// Whether the edges of `a` and `b` are at most [`SNAP_SLACK`] apart.
fn near(a: Rectangle<i32, Physical>, b: Rectangle<i32, Physical>) -> bool {
    let close = |p: Point<i32, Physical>, q: Point<i32, Physical>| (p.x - q.x).abs() <= SNAP_SLACK && (p.y - q.y).abs() <= SNAP_SLACK;
    let far = |r: Rectangle<i32, Physical>| r.loc + Point::from((r.size.w, r.size.h));
    close(a.loc, b.loc) && close(far(a), far(b))
}

#[cfg(test)]
mod tests {
    use super::super::plan::Plan;
    use super::*;
    use nova_anim::RectF;
    use smithay::{
        backend::renderer::{element::Id, utils::CommitCounter},
        utils::{Physical, Rectangle},
    };

    fn sig(glass: (f32, f32), under: &[(&Id, (i32, i32), bool)]) -> Sig {
        Sig {
            plan: Plan::new(RectF::new(glass.0, glass.1, 200.0, 40.0), 8.0, 1.0),
            style: [0.0; 8],
            under: under.iter().map(|(id, at, look)| ((*id).clone(), CommitCounter::default(), Rectangle::<i32, Physical>::new((*at).into(), (400, 300).into()), 0, *look)).collect(),
        }
    }

    #[test]
    fn glass_moving_with_what_is_under_it_is_held_moved() {
        let (wall, window, shadow) = (Id::new(), Id::new(), Id::new());
        let was = sig((100.0, 60.0), &[(&wall, (0, 0), false), (&shadow, (-10, 90), true), (&window, (0, 100), false)]);
        // The desktop slid 37 px left: the window and its shadow with it, the wallpaper not.
        let now = sig((63.0, 60.0), &[(&wall, (0, 0), false), (&shadow, (-47, 90), true), (&window, (-37, 100), false)]);
        let moves = Hold { moves: true, ..Hold::default() };
        assert_eq!(held(moves, &was, &now), Held::Moved);
        assert_eq!(held(Hold::default(), &was, &now), Held::No, "no hold asked");
        assert_eq!(held(Hold { looks: true, ..Hold::default() }, &was, &now), Held::No, "moved shapes are not looks");
        // Snapped a pixel apart from its glass: still along.
        let snapped = sig((63.0, 60.0), &[(&wall, (0, 0), false), (&window, (-38, 100), false)]);
        let mut was2 = sig((100.0, 60.0), &[(&wall, (0, 0), false), (&window, (0, 100), false)]);
        assert_eq!(held(moves, &was2, &snapped), Held::Moved);
        was2.under[1].2.size.w += 4;
        assert_eq!(held(moves, &was2, &snapped), Held::No, "grown: not the same shape");
        // The window went its own way: not held.
        let apart = sig((63.0, 60.0), &[(&wall, (0, 0), false), (&window, (-30, 100), false)]);
        assert_eq!(held(moves, &was, &apart), Held::No);
        // Another window came under it.
        let other = Id::new();
        let more = sig((63.0, 60.0), &[(&wall, (0, 0), false), (&window, (-37, 100), false), (&other, (0, 100), false)]);
        assert_eq!(held(moves, &was, &more), Held::No);
        // A step under a pixel: the glass stayed, the window snapped a pixel off.
        let step = sig((100.0, 60.0), &[(&wall, (0, 0), false), (&window, (1, 100), false)]);
        let was1 = sig((100.0, 60.0), &[(&wall, (0, 0), false), (&window, (0, 100), false)]);
        assert_eq!(held(moves, &was1, &step), Held::Moved);
    }

    #[test]
    fn glass_moved_over_shapes_that_all_stood_still_is_made_again() {
        // T64b: the dock's glass made while it slid away (the command bar
        // opening), at rest again when the desktops start to slide: nothing
        // under it moved with it, it now lies over other wallpaper. Held as
        // moved, it showed the wallpaper of where it was made, nearly all
        // ground (it was made partly off the screen) all through the slide.
        let (wall, window) = (Id::new(), Id::new());
        let moves = Hold { moves: true, looks: true, poses: false };
        let was = sig((100.0, 120.0), &[(&wall, (0, 0), false), (&window, (0, 100), false)]);
        let back = sig((100.0, 60.0), &[(&wall, (0, 0), false), (&window, (0, 100), false)]);
        assert_eq!(held(moves, &was, &back), Held::No, "the glass moved, nothing under it with it");
        let alone = sig((100.0, 60.0), &[(&wall, (0, 0), false)]);
        assert_eq!(held(moves, &sig((100.0, 120.0), &[(&wall, (0, 0), false)]), &alone), Held::No, "over the wallpaper only");
    }

    #[test]
    fn glass_over_shapes_that_only_look_different_is_held_as_made() {
        let (window, dim, lit) = (Id::new(), Id::new(), Id::new());
        let was = sig((100.0, 60.0), &[(&dim, (-10, 90), true), (&window, (0, 100), false)]);
        let now = sig((100.0, 60.0), &[(&dim, (-10, 90), true), (&lit, (-14, 86), true), (&window, (0, 100), false)]);
        let looks = Hold { looks: true, ..Hold::default() };
        assert_eq!(held(looks, &was, &now), Held::Looks);
        let both = Hold { looks: true, moves: true, poses: false };
        assert_eq!(held(both, &was, &now), Held::Looks, "still where it was: kept as made");
    }

    #[test]
    fn glass_over_windows_that_come_and_go_is_held_while_as_many_shapes_are_under_it() {
        let (wall, window, picture) = (Id::new(), Id::new(), Id::new());
        let poses = Hold { poses: true, ..Hold::default() };
        // A window coming in grows under the dock, its glass with it; its plates fade in anew.
        let was = sig((100.0, 60.0), &[(&wall, (0, 0), false), (&window, (40, 100), false)]);
        let grown = sig((96.0, 58.0), &[(&wall, (0, 0), false), (&Id::new(), (20, 90), false)]);
        assert_eq!(held(poses, &was, &grown), Held::Looks);
        assert_eq!(held(Hold::default(), &was, &grown), Held::No);
        // A window raised over it, or gone from under it: made again.
        let more = sig((100.0, 60.0), &[(&wall, (0, 0), false), (&window, (40, 100), false), (&picture, (0, 0), false)]);
        assert_eq!(held(poses, &was, &more), Held::No);
    }
}
