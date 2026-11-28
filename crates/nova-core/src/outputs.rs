// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Geometry of several monitors in one logical space: where outputs go
//! when nobody placed them, which output a point is on, and keeping the
//! pointer on their union. Logical pixels throughout, as the windows'
//! frames are.

use crate::Rect;

/// One output to place: its logical size, and where the settings put it
/// if they do.
pub type Placement = ((f32, f32), Option<(f32, f32)>);

/// Positions for outputs of logical `sizes`, in this order: one placed in
/// the settings stays there; the others follow left to right, each just
/// right of everything placed before it, along the top edge.
pub fn arrange(outputs: &[Placement]) -> Vec<(f32, f32)> {
    let placed_right = outputs
        .iter()
        .filter_map(|((w, _), at)| at.map(|(x, _)| x + w))
        .fold(f32::NEG_INFINITY, f32::max);
    let mut right = if placed_right.is_finite() { placed_right.max(0.0) } else { 0.0 };
    outputs
        .iter()
        .map(|&((w, _), at)| match at {
            Some(at) => at,
            None => {
                let x = right;
                right += w;
                (x, 0.0)
            }
        })
        .collect()
}

/// The screen a point is on: inside it, right and bottom edges excluded.
pub fn screen_at(screens: &[Rect], (x, y): (f64, f64)) -> Option<usize> {
    screens.iter().position(|s| {
        x >= s.x as f64 && y >= s.y as f64 && x < (s.x + s.w) as f64 && y < (s.y + s.h) as f64
    })
}

/// The point kept on the screens: as it is on one of them, else the
/// nearest point of the nearest one. A pointer pushed against an edge
/// with no screen behind it stays at the edge; where two screens touch it
/// crosses over. No screens: the point as it is. A screen narrower or
/// lower than a pixel (an output being plugged in, not yet sized) holds
/// the point at its corner.
pub fn clamp_to(screens: &[Rect], (x, y): (f64, f64)) -> (f64, f64) {
    if screen_at(screens, (x, y)).is_some() {
        return (x, y);
    }
    screens
        .iter()
        .map(|s| {
            // `f64::clamp` panics when the low end is above the high one.
            let last = |start: f32, len: f32| ((start + len) as f64 - 1.0).max(start as f64);
            let p = (x.clamp(s.x as f64, last(s.x, s.w)), y.clamp(s.y as f64, last(s.y, s.h)));
            ((p.0 - x).powi(2) + (p.1 - y).powi(2), p)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or((x, y), |(_, p)| p)
}

/// The smallest rectangle around all screens (an absolute pointing
/// device spans it); an empty rectangle at the origin without any.
pub fn bounds(screens: &[Rect]) -> Rect {
    let Some(first) = screens.first() else { return Rect::new(0.0, 0.0, 0.0, 0.0) };
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x + first.w, first.y + first.h);
    for s in &screens[1..] {
        x0 = x0.min(s.x);
        y0 = y0.min(s.y);
        x1 = x1.max(s.x + s.w);
        y1 = y1.max(s.y + s.h);
    }
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unplaced_outputs_go_left_to_right_after_the_placed_ones() {
        assert_eq!(arrange(&[((1920.0, 1080.0), None)]), [(0.0, 0.0)]);
        assert_eq!(arrange(&[((1920.0, 1080.0), None), ((1280.0, 1024.0), None)]), [(0.0, 0.0), (1920.0, 0.0)]);
        // A monitor placed on the left in the settings: the others go right of it.
        let placed = arrange(&[((1920.0, 1080.0), None), ((1280.0, 1024.0), Some((-1280.0, 0.0)))]);
        assert_eq!(placed, [(0.0, 0.0), (-1280.0, 0.0)]);
        let placed = arrange(&[((1920.0, 1080.0), Some((0.0, 200.0))), ((800.0, 600.0), None), ((640.0, 480.0), None)]);
        assert_eq!(placed, [(0.0, 200.0), (1920.0, 0.0), (2720.0, 0.0)]);
    }

    fn two() -> [Rect; 2] {
        [Rect::new(0.0, 0.0, 1920.0, 1080.0), Rect::new(1920.0, 0.0, 1280.0, 1024.0)]
    }

    #[test]
    fn the_pointer_crosses_where_screens_touch_and_stops_at_open_edges() {
        let s = two();
        assert_eq!(screen_at(&s, (1919.5, 500.0)), Some(0));
        assert_eq!(screen_at(&s, (1920.0, 500.0)), Some(1));
        assert_eq!(screen_at(&s, (2000.0, 1050.0)), None, "below the shorter screen");
        assert_eq!(clamp_to(&s, (2500.0, 300.0)), (2500.0, 300.0));
        assert_eq!(clamp_to(&s, (5000.0, 300.0)), (3199.0, 300.0), "right edge of the right screen");
        assert_eq!(clamp_to(&s, (-5.0, -5.0)), (0.0, 0.0));
        assert_eq!(clamp_to(&s, (2100.0, 1060.0)), (2100.0, 1023.0), "the corner below the shorter screen is off");
        // One screen: exactly the old clamp to the output.
        let one = [Rect::new(0.0, 0.0, 1280.0, 800.0)];
        assert_eq!(clamp_to(&one, (2000.0, -5.0)), (1279.0, 0.0));
        assert_eq!(clamp_to(&[], (7.0, 8.0)), (7.0, 8.0));
        // An output plugged in and not sized yet: no panic.
        let empty = [Rect::new(100.0, 50.0, 0.0, 0.0)];
        assert_eq!(clamp_to(&empty, (900.0, 900.0)), (100.0, 50.0));
        assert_eq!(clamp_to(&[Rect::new(0.0, 0.0, 0.5, 600.0)], (10.0, 10.0)), (0.0, 10.0));
    }

    #[test]
    fn bounds_span_every_screen() {
        assert_eq!(bounds(&two()), Rect::new(0.0, 0.0, 3200.0, 1080.0));
        assert_eq!(bounds(&[Rect::new(-100.0, 50.0, 100.0, 100.0)]), Rect::new(-100.0, 50.0, 100.0, 100.0));
    }
}
