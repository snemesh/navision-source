// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether what is under a window shows through its body: a client that
//! draws its window as glass (the apps on nova-app clear it to nothing)
//! declares no opaque region over it, and NovaOS frosts all of its frame,
//! not only the title bar over the top of an opaque body.

use smithay::{
    backend::renderer::utils::RendererSurfaceStateUserData,
    desktop::Window,
    utils::{Logical, Point, Rectangle},
    wayland::{
        compositor::{with_surface_tree_downward, TraversalAction},
        seat::WaylandFocus,
    },
};

/// How far in from the body's edges it may be clear and still be opaque:
/// rounded corners and a hairline along the edge.
const EDGE: i32 = 16;

/// Whether `w`'s body lets what is under it show through: none of its
/// surfaces (subsurfaces at their places) declare it opaque.
pub fn shows_through(w: &Window) -> bool {
    let Some(surface) = w.wl_surface() else { return false };
    let mut opaque = Vec::new();
    with_surface_tree_downward(
        &surface,
        Point::<i32, Logical>::from((0, 0)),
        |_, states, at| match states.data_map.get::<RendererSurfaceStateUserData>().and_then(|d| d.lock().ok()?.view()) {
            Some(view) => TraversalAction::DoChildren(*at + view.offset),
            None => TraversalAction::SkipChildren,
        },
        |_, states, at| {
            let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else { return };
            let Ok(data) = data.lock() else { return };
            let Some(view) = data.view() else { return };
            let at = *at + view.offset;
            opaque.extend(data.opaque_regions().unwrap_or_default().iter().map(|r| Rectangle::new(r.loc + at, r.size)));
        },
        |_, _, _| true,
    );
    clear_inside(w.geometry(), &opaque)
}

/// Whether some of `body` (the window geometry), away from its edges, is
/// not covered by the `opaque` rectangles.
fn clear_inside(body: Rectangle<i32, Logical>, opaque: &[Rectangle<i32, Logical>]) -> bool {
    let (w, h) = (body.size.w - 2 * EDGE, body.size.h - 2 * EDGE);
    if w <= 0 || h <= 0 {
        return false;
    }
    let inner = Rectangle::new(body.loc + Point::from((EDGE, EDGE)), (w, h).into());
    !inner.subtract_rects(opaque.iter().copied()).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_body_with_no_opaque_region_shows_through() {
        assert!(clear_inside(rect(0, 0, 800, 600), &[]));
    }

    #[test]
    fn an_opaque_body_does_not_even_with_rounded_corners() {
        let body = rect(0, 0, 800, 600);
        assert!(!clear_inside(body, &[body]));
        // GTK leaves its corners out of the region, a strip at a time.
        let corners = [rect(12, 0, 776, 12), rect(0, 12, 800, 576), rect(12, 588, 776, 12)];
        assert!(!clear_inside(body, &corners));
        // A client shadow around the geometry, the region on the body only.
        assert!(!clear_inside(rect(30, 30, 800, 600), &[rect(30, 30, 800, 600)]));
    }

    #[test]
    fn a_clear_part_of_the_body_shows_through() {
        let body = rect(0, 0, 800, 600);
        // A glass sidebar beside an opaque list.
        assert!(clear_inside(body, &[rect(220, 0, 580, 600)]));
        // An opaque subsurface over part of a clear one.
        assert!(clear_inside(body, &[rect(0, 52, 800, 300)]));
    }

    #[test]
    fn a_window_too_small_for_glass_does_not() {
        assert!(!clear_inside(rect(0, 0, 20, 400), &[]));
    }
}
