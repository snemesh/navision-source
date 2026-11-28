// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A backdrop brought up to date where what is under it changed, as KWin's
//! blur does it: a terminal under glass that printed a line, a spinner, the
//! text an app streams in are drawn again only around themselves, and the
//! glass reports only that part as damage, so the frame redraws a strip
//! instead of the whole pane and everything over it.
//!
//! The blur is a chain ([`super::Backdrop::make`]): what is under the glass drawn
//! small, halved down to the blur's texels, blurred across, blurred down.
//! A changed rect of the area, widened to whole texels of the blur
//! (`shrink` px), changes the same texels of the drawn and halved textures
//! (each halved texel is the mean of its own block); the blur across widens
//! it by its reach left and right, the blur down by its reach up and down.
//! Every other texel of each step was made from what did not change, so the
//! steps of the last make keep them, and each step is drawn again only in
//! its part: the same texels a whole make gives.

use super::{chain, Kept, Plan};
use smithay::{
    backend::renderer::{
        element::RenderElement,
        gles::{ffi, GlesError, GlesRenderer, GlesTexProgram, Uniform},
        Bind, Color32F, Frame, Renderer, Texture,
    },
    utils::{Physical, Rectangle, Scale, Size, Transform},
};

/// What a change under a backdrop makes again, in physical px of its
/// area (relative to it): the part drawn and halved, the part blurred
/// across, and the part blurred down — what the glass shows anew. Each
/// list is of rects apart: a texel drawn twice would be blended twice.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Regions {
    pub(super) drawn: Vec<Rectangle<i32, Physical>>,
    pub(super) across: Vec<Rectangle<i32, Physical>>,
    pub(super) down: Vec<Rectangle<i32, Physical>>,
}

impl Regions {
    /// The regions of `plan`'s backdrop that `damage` (physical px, on the
    /// output) makes again; `None` when nothing of it is in the area, or
    /// when what is made again is half the area or more: a whole make then
    /// costs about as much, in fewer draws.
    pub(super) fn of(plan: &Plan, damage: &[Rectangle<i32, Physical>]) -> Option<Self> {
        let area = plan.area;
        let whole = Rectangle::from_size(area.size);
        let k = plan.shrink;
        let reach = plan.reach.ceil() as i32 * k;
        let drawn: Vec<_> = damage
            .iter()
            .filter_map(|d| d.intersection(area))
            .map(|d| align(Rectangle::new(d.loc - area.loc, d.size), k).intersection(whole).unwrap_or_default())
            .filter(|d| !d.is_empty())
            .collect();
        if drawn.is_empty() {
            return None;
        }
        let drawn = apart(drawn);
        let across = apart(drawn.iter().filter_map(|d| widen(*d, reach, 0).intersection(whole)).collect());
        let down = apart(across.iter().filter_map(|d| widen(*d, 0, reach).intersection(whole)).collect());
        let made: i64 = down.iter().map(|d| i64::from(d.size.w) * i64::from(d.size.h)).sum();
        (made * 2 < i64::from(area.size.w) * i64::from(area.size.h)).then_some(Self { drawn, across, down })
    }

    /// What the glass at `glass` (physical px, on the output) shows anew,
    /// relative to it: the part blurred down, a texel more each way (the
    /// glass reads the blur between texels, so pixels up to half a texel
    /// out mix a texel of the part), and as far again as its `lens`
    /// (physical px) bends what it shows.
    pub(super) fn shown(&self, plan: &Plan, lens: f32) -> Vec<Rectangle<i32, Physical>> {
        let bend = plan.shrink + if lens > 0.0 { lens.ceil() as i32 + 1 } else { 0 };
        let glass = plan.glass;
        self.down
            .iter()
            .filter_map(|d| widen(Rectangle::new(d.loc + plan.area.loc, d.size), bend, bend).intersection(glass))
            .map(|d| Rectangle::new(d.loc - glass.loc, d.size))
            .collect()
    }
}

/// Whether `kept`'s steps are those of a make of `plan`: what a part of
/// it is drawn over.
pub(super) fn fits(kept: &Kept, plan: &Plan) -> bool {
    let (drawn, halves, low) = sizes(plan);
    let want = std::iter::once(drawn).chain(halves).chain(std::iter::once(low));
    let size = |px: Px| Size::from((px.0.max(1), px.1.max(1)));
    kept.texture.size() == size(low) && kept.steps.len() == want.clone().count() && kept.steps.iter().zip(want).all(|(t, px)| t.size() == size(px))
}

/// Texels of a texture, wide and high.
type Px = (i32, i32);

/// The sizes of a make's steps: what is drawn, each half, the blur's texture.
pub(super) fn sizes(plan: &Plan) -> (Px, Vec<Px>, Px) {
    let pre = plan.pre();
    let drawn = (plan.area.size.w / pre, plan.area.size.h / pre);
    let mut halves = Vec::new();
    let mut px = drawn;
    while px.0 > plan.low().0 {
        px = (px.0 / 2, px.1 / 2);
        halves.push(px);
    }
    (drawn, halves, px)
}

/// Make `kept` (a make of `plan`, [`fits`]) again in `regions` from
/// `under` on `ground`: its steps and its texture are drawn over in place.
#[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, the blur, our framebuffer, the backdrop, what is under it, where
pub(super) fn remake<E: RenderElement<GlesRenderer>>(
    renderer: &mut GlesRenderer,
    blur: &GlesTexProgram,
    fbo: ffi::types::GLuint,
    kept: &Kept,
    under: &[&E],
    plan: &Plan,
    ground: Color32F,
    scale: Scale<f64>,
    regions: &Regions,
) -> Result<(), GlesError> {
    let (drawn, halves, low) = sizes(plan);
    let [first, halved @ .., across] = kept.steps.as_slice() else { return Ok(()) };
    let pre = plan.pre();
    // Every step is drawn in the frame's coordinates: what is drawn, at `pre`.
    let at = |rects: &[Rectangle<i32, Physical>]| -> Vec<_> { rects.iter().map(|r| Rectangle::new((r.loc.x / pre, r.loc.y / pre).into(), (r.size.w / pre, r.size.h / pre).into())).collect() };
    let (part, across_part, down_part) = (at(&regions.drawn), at(&regions.across), at(&regions.down));
    let blur_along = |dir: (f32, f32)| [Uniform::new("dir", dir), Uniform::new("sigma", plan.sigma), Uniform::new("reach", plan.reach)];
    let (w, h) = (low.0 as f32, low.1 as f32);
    let size: Size<i32, Physical> = drawn.into();
    let all = Rectangle::from_size(size);
    // Bound to the texture only the last step draws into, as a make is.
    let mut texture = kept.texture.clone();
    let mut fb = renderer.bind(&mut texture)?;
    let mut frame = renderer.render(&mut fb, size, Transform::Normal)?;
    chain::target(&mut frame, fbo, first, drawn)?;
    frame.clear(ground, &part)?;
    for e in under {
        let dst = plan.place(e.geometry(scale));
        let damage: Vec<_> = part.iter().filter_map(|p| p.intersection(dst)).map(|p| Rectangle::new(p.loc - dst.loc, p.size)).collect();
        if !damage.is_empty() {
            e.draw(&mut frame, e.src(), dst, &damage, &[])?;
        }
    }
    let mut from = (first, drawn);
    for (to, &to_px) in halved.iter().zip(&halves) {
        chain::step(&mut frame, all, fbo, from.0, from.1, to, to_px, None, &[], Some(&part))?;
        from = (to, to_px);
    }
    chain::step(&mut frame, all, fbo, from.0, from.1, across, low, Some(blur), &blur_along((1.0 / w, 0.0)), Some(&across_part))?;
    chain::step(&mut frame, all, fbo, across, low, &kept.texture, low, Some(blur), &blur_along((0.0, 1.0 / h)), Some(&down_part))?;
    chain::detach(&mut frame, fbo)?;
    frame.finish().map(|_| ())
}

/// `r` grown out to whole multiples of `k` px each way.
fn align(r: Rectangle<i32, Physical>, k: i32) -> Rectangle<i32, Physical> {
    let (x0, y0) = (r.loc.x.div_euclid(k) * k, r.loc.y.div_euclid(k) * k);
    let up = |v: i32| (v + k - 1).div_euclid(k) * k;
    let (x1, y1) = (up(r.loc.x + r.size.w), up(r.loc.y + r.size.h));
    Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into())
}

/// `r` grown by `dx` left and right and `dy` up and down.
fn widen(r: Rectangle<i32, Physical>, dx: i32, dy: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((r.loc.x - dx, r.loc.y - dy).into(), (r.size.w + 2 * dx, r.size.h + 2 * dy).into())
}

/// `rects` made apart: any two that overlap become the rect around both,
/// until none do. A few rects a change: the square cost is nothing.
fn apart(mut rects: Vec<Rectangle<i32, Physical>>) -> Vec<Rectangle<i32, Physical>> {
    let mut i = 0;
    while i < rects.len() {
        match (i + 1..rects.len()).find(|&j| rects[i].overlaps(rects[j])) {
            Some(j) => {
                let other = rects.swap_remove(j);
                rects[i] = rects[i].merge(other);
                // The bigger one may overlap those checked already.
                i = 0;
            }
            None => i += 1,
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// A terminal's frost: a window 1500 × 800 at 1.5, blurred 24 px.
    fn frost() -> Plan {
        Plan::new(RectF::new(500.0, 300.0, 1500.0, 800.0), 24.0, 1.5)
    }

    #[test]
    fn a_line_printed_under_glass_makes_a_strip_again() {
        let plan = frost();
        let k = plan.shrink;
        let reach = plan.reach as i32 * k;
        // One line of text in the middle of the window.
        let line = rect(plan.glass.loc.x - 10, plan.glass.loc.y + 600, plan.glass.size.w + 20, 30);
        let r = Regions::of(&plan, &[line]).expect("a strip is worth it");
        assert_eq!(r.drawn.len(), 1);
        let d = r.drawn[0];
        assert_eq!((d.loc.x % k, d.loc.y % k, d.size.w % k, d.size.h % k), (0, 0, 0, 0), "whole texels of the blur");
        let rel = Rectangle::new(line.loc - plan.area.loc, line.size);
        assert!(d.contains_rect(rel), "{d:?} holds {rel:?}");
        assert_eq!(r.across[0], widen(d, reach, 0).intersection(Rectangle::from_size(plan.area.size)).unwrap());
        assert_eq!(r.down[0], widen(r.across[0], 0, reach).intersection(Rectangle::from_size(plan.area.size)).unwrap());
        // What the glass shows anew: the strip, as wide as the glass.
        let shown = r.shown(&plan, 0.0);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].size.w, plan.glass.size.w);
        assert!(shown[0].size.h < plan.glass.size.h / 3, "{:?}", shown[0]);
    }

    #[test]
    fn a_change_over_most_of_it_is_made_whole() {
        let plan = frost();
        assert_eq!(Regions::of(&plan, &[plan.glass]), None, "a window that drew all of itself");
        assert_eq!(Regions::of(&plan, &[rect(-5000, -5000, 10, 10)]), None, "nothing in the area");
    }

    #[test]
    fn regions_stay_apart_and_inside_the_area() {
        let plan = frost();
        let a = rect(plan.glass.loc.x + 200, plan.glass.loc.y + 200, 40, 40);
        // Close enough that their blurs meet, and one off the area's edge.
        let b = rect(plan.glass.loc.x + 260, plan.glass.loc.y + 230, 40, 40);
        let edge = rect(plan.area.loc.x - 50, plan.area.loc.y + 900, 120, 20);
        let r = Regions::of(&plan, &[a, b, edge]).unwrap();
        let whole = Rectangle::from_size(plan.area.size);
        for list in [&r.drawn, &r.across, &r.down] {
            for (i, x) in list.iter().enumerate() {
                assert!(whole.contains_rect(*x), "{x:?}");
                assert!(list[i + 1..].iter().all(|y| !x.overlaps(*y)), "apart: {list:?}");
            }
        }
        assert!(r.down.len() <= r.across.len() && r.across.len() <= r.drawn.len());
    }

    #[test]
    fn a_lens_widens_what_the_glass_shows_anew() {
        let plan = Plan::new(RectF::new(100.0, 100.0, 1200.0, 900.0), 12.0, 1.5);
        let dot = rect(plan.glass.loc.x + 600, plan.glass.loc.y + 600, 4, 4);
        let r = Regions::of(&plan, &[dot]).unwrap();
        let (flat, bent) = (r.shown(&plan, 0.0)[0], r.shown(&plan, 7.5)[0]);
        assert_eq!(bent, widen(flat, 9, 9));
        let texel = Rectangle::new(r.down[0].loc + plan.area.loc - plan.glass.loc, r.down[0].size);
        assert_eq!(flat, widen(texel, plan.shrink, plan.shrink), "a texel more each way");
    }

    #[test]
    fn apart_merges_what_overlaps_until_nothing_does() {
        let merged = apart(vec![rect(0, 0, 10, 10), rect(20, 0, 10, 10), rect(5, 5, 20, 2), rect(100, 100, 1, 1)]);
        assert_eq!(merged.len(), 2);
        assert!(merged.contains(&rect(0, 0, 30, 10)));
        assert_eq!(align(rect(5, 7, 10, 2), 8), rect(0, 0, 16, 16));
        assert_eq!(align(rect(-3, 0, 2, 8), 4), rect(-4, 0, 4, 8));
    }
}
