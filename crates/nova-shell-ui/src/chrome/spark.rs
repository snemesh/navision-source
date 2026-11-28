// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The light that runs round a window's accent outline while an agent works
//! in it ([`WinInfo::spark`]): a short comet of soft glints that hugs the
//! rounded frame from outside — a bright head in the accent's light end,
//! a tail that cools into its deep end and fades. The glints are shadows
//! drawn under the frame's plate, so only their outer half shows, on the
//! outline itself. Where on the way round it is comes from the compositor.

use super::*;

/// Between two glints of the tail, logical px along the frame.
const STEP: f32 = 2.5;
/// The tail: this share of the way round, no longer than `TAIL_MAX` px.
const TAIL: f32 = 0.2;
const TAIL_MAX: f32 = 180.0;
/// How far outside the frame the outline is.
const RING: f32 = 1.0;

/// Where a spark is: `at` the share of the way round (0 to 1, clockwise
/// from the top left corner's end), `glow` how strong it shows (0 to 1:
/// it fades in when work starts and out when it ends).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spark {
    pub at: f32,
    pub glow: f32,
}

/// How far round the rounded rectangle `f` (corner radius `r`) is.
pub(super) fn perimeter(f: RectF, r: f32) -> f32 {
    let r = r.min(f.w / 2.0).min(f.h / 2.0).max(0.0);
    2.0 * (f.w - 2.0 * r) + 2.0 * (f.h - 2.0 * r) + std::f32::consts::TAU * r
}

/// The point `s` px clockwise round `f` from the end of its top left
/// corner: along the top, down the right, back along the bottom, up the
/// left, each corner an arc of radius `r`.
pub(super) fn along(f: RectF, r: f32, s: f32) -> (f32, f32) {
    use std::f32::consts::FRAC_PI_2;
    let r = r.min(f.w / 2.0).min(f.h / 2.0).max(0.0);
    let (w, h) = (f.w - 2.0 * r, f.h - 2.0 * r);
    let arc = FRAC_PI_2 * r;
    let mut s = s.rem_euclid(perimeter(f, r).max(f32::EPSILON));
    // Each side, then the corner after it: (length, start, direction or corner centre).
    let corner = |cx: f32, cy: f32, from: f32, t: f32| {
        let a = from + if r > 0.0 { t / r } else { 0.0 };
        (cx + r * a.cos(), cy + r * a.sin())
    };
    let sides = [(w, (f.x + r, f.y), (1.0, 0.0)), (h, (f.x + f.w, f.y + r), (0.0, 1.0)), (w, (f.x + f.w - r, f.y + f.h), (-1.0, 0.0)), (h, (f.x, f.y + f.h - r), (0.0, -1.0))];
    let corners = [(f.x + f.w - r, f.y + r, -FRAC_PI_2), (f.x + f.w - r, f.y + f.h - r, 0.0), (f.x + r, f.y + f.h - r, FRAC_PI_2), (f.x + r, f.y + r, std::f32::consts::PI)];
    for (k, (len, (x, y), (dx, dy))) in sides.into_iter().enumerate() {
        if s <= len {
            return (x + dx * s, y + dy * s);
        }
        s -= len;
        if s <= arc {
            let (cx, cy, from) = corners[k];
            return corner(cx, cy, from, s);
        }
        s -= arc;
    }
    (f.x + r, f.y)
}

/// The glints of `spark` round window `id`'s frame `f` (radius `r`):
/// `lit` 0 → 1 as focus lights the window, an unfocused one's spark is
/// fainter. Pushed where they are drawn: under the frame's plate, inside
/// the span of the window's own opacity `window`.
pub(super) fn spark(c: &mut Ctx, id: u64, f: RectF, r: f32, spark: Spark, lit: f32, window: f32) {
    let glow = spark.glow.clamp(0.0, 1.0) * (0.5 + 0.5 * lit.clamp(0.0, 1.0));
    if glow <= 0.0 {
        return;
    }
    // How strong it shows is a span of its own: the glints keep their
    // colours as it fades in and out, so their shadows are not made again.
    if glow < 1.0 {
        c.prims.push(Prim::Opacity(window * glow));
    }
    let [light, deep] = c.accent();
    // On the accent outline itself: a pixel outside the frame.
    let ring = RectF::new(f.x - RING, f.y - RING, f.w + 2.0 * RING, f.h + 2.0 * RING);
    let r = r + RING;
    let way = perimeter(ring, r);
    let tail = (way * TAIL).min(TAIL_MAX);
    let head = spark.at.rem_euclid(1.0) * way;
    let n = (tail / STEP) as usize;
    // From the tail's end to the head, so the head is drawn on top.
    for k in (0..=n).rev() {
        let t = k as f32 / n.max(1) as f32;
        let (x, y) = along(ring, r, head - k as f32 * STEP);
        // Bright at the head, then a long soft fall, cooling into the deep end.
        let a = (1.0 - t).powf(1.1);
        let color = Color::WHITE.mix(light, 0.55).mix(deep, t).with_alpha(0.95 * a);
        c.shadows(&format!("w{id}-spark{k}"), dot((x, y)), 0.5, &[(0.0, 5.0, 1.6, color)]);
    }
    // A halo round the head in the accent, and its white-hot core.
    let (x, y) = along(ring, r, head);
    c.shadows(&format!("w{id}-spark-halo"), dot((x, y)), 0.5, &[(0.0, 22.0, 6.0, Color::WHITE.mix(light, 0.5).with_alpha(0.6))]);
    let core = Color::WHITE.mix(light, 0.2).with_alpha(1.0);
    c.shadows(&format!("w{id}-spark-core"), dot((x, y)), 0.5, &[(0.0, 4.0, 2.6, core)]);
    if glow < 1.0 {
        c.prims.push(Prim::Opacity(window));
    }
}

/// The 1 px square at `(x, y)` a glint grows from: its spread and blur
/// make the light, and a shadow's cut-out of its own shape is too small to see.
fn dot((x, y): (f32, f32)) -> RectF {
    RectF::new(x - 0.5, y - 0.5, 1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::super::testkit::{input, theme, win, Mono};
    use super::*;

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
    }

    #[test]
    fn the_way_round_follows_the_sides_and_the_corners() {
        let f = RectF::new(10.0, 20.0, 200.0, 100.0);
        let r = 20.0;
        let arc = std::f32::consts::FRAC_PI_2 * r;
        assert!((perimeter(f, r) - (2.0 * 160.0 + 2.0 * 60.0 + 4.0 * arc)).abs() < 0.01);
        assert!(near(along(f, r, 0.0), (30.0, 20.0)), "from the top left corner's end");
        assert!(near(along(f, r, 160.0), (190.0, 20.0)), "the top's end");
        assert!(near(along(f, r, 160.0 + arc), (210.0, 40.0)), "round the top right corner");
        assert!(near(along(f, r, 160.0 + arc + 60.0), (210.0, 100.0)), "down the right");
        let half = along(f, r, 160.0 + arc / 2.0);
        let d = ((half.0 - 190.0).powi(2) + (half.1 - 40.0).powi(2)).sqrt();
        assert!((d - r).abs() < 0.01, "on the corner's arc: {half:?}");
        assert!(near(along(f, r, perimeter(f, r)), along(f, r, 0.0)), "a whole way round is back at the start");
        assert!(near(along(f, r, -10.0), along(f, r, perimeter(f, r) - 10.0)), "behind the start wraps");
    }

    #[test]
    fn a_working_window_has_a_spark_on_its_outline_and_a_resting_one_none() {
        let theme = theme();
        let spark = |s: Option<Spark>| {
            let windows = [WinInfo { spark: s, ..win(3, true) }];
            super::super::window::windows_alone(&input(&theme, &windows), &mut Mono)
        };
        let glints = |prims: &[Prim]| prims.iter().filter(|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("w3-spark"))).count();
        assert_eq!(glints(&spark(None)), 0);
        assert_eq!(glints(&spark(Some(Spark { at: 0.3, glow: 0.0 }))), 0, "faded out: nothing");
        let lit = spark(Some(Spark { at: 0.3, glow: 1.0 }));
        assert!(glints(&lit) > 20, "a comet of glints: {}", glints(&lit));
        // Under the frame's plate: only the part outside the frame shows.
        let plate = lit.iter().position(|p| matches!(p, Prim::Plate { id, .. } if id == "w3-frame")).unwrap();
        let last = lit.iter().rposition(|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("w3-spark"))).unwrap();
        assert!(last < plate, "under the plate");
        let f = win(3, true).frame;
        for p in &lit {
            if let Prim::Shadow { id, frame, .. } = p {
                if id.starts_with("w3-spark") {
                    let (cx, cy) = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
                    let edge = (cx - f.x).abs().min((cx - f.x - f.w).abs()).min((cy - f.y).abs()).min((cy - f.y - f.h).abs());
                    assert!(edge < theme.radius.outer, "{id} on the outline: {frame:?}");
                }
            }
        }
    }
}
