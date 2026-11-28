// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window under the pointer stays off the overlay planes. On amdgpu
//! (DCN) there is no cursor plane of its own: each pipe blends the cursor
//! into its plane, and which pipe draws it, at what scale, is the kernel's
//! choice (native or overlay cursor mode). Live 2026-10-30, after windows
//! first went on overlay planes (#537, #550), the cursor vanished over a
//! Chrome window and came back as it left it; the protocol was clean in a
//! sandbox copy (every cursor Chrome asked for was the one NovaOS held,
//! `docs/SANDBOX.md`), and a screenshot, drawn without planes, has the
//! pointer. So a frame with the pointer over a window draws that window
//! into the picture, under the cursor plane, as before #537, and the cursor
//! is not moved outside the frames ([`super::super::cursor_move`]) onto a
//! window the last frame put on a plane: a frame takes it off first. The
//! window goes back on its plane with its first frame after the pointer
//! left it.
//!
//! The pointer's reach is the rectangle its elements covered in the last
//! frame, around its hotspot: the arrow, a resize arrow or a client's own
//! cursor, with the agent's halo.

use crate::{render::compose::Composed, windows::wm::WindowManager};
use smithay::{
    backend::{
        drm::compositor::FrameFlags,
        renderer::element::{Element, Id},
    },
    output::Output,
    utils::{Physical, Point, Rectangle, Scale},
    wayland::{
        compositor::{with_surface_tree_downward, TraversalAction},
        seat::WaylandFocus,
    },
};

/// What the last frame on a monitor tells of the pointer and the planes.
#[derive(Debug, Default)]
pub(in crate::backend::udev) struct PointerOverPlanes {
    /// Where the pointer's elements reached, from its hotspot.
    reach: Option<Rectangle<i32, Physical>>,
    /// What the last frame put on overlay planes.
    planes: Vec<Rectangle<i32, Physical>>,
}

impl PointerOverPlanes {
    /// A frame draws the pointer's elements over `reach` with its hotspot
    /// at `hotspot` (both on the monitor, physical px; no reach: no pointer
    /// on it).
    pub(in crate::backend::udev) fn pointer_drawn(&mut self, hotspot: Point<i32, Physical>, reach: Option<Rectangle<i32, Physical>>) {
        self.reach = reach.map(|r| Rectangle::new(r.loc - hotspot, r.size));
    }

    /// The frame put `planes` on the overlay planes.
    pub(in crate::backend::udev) fn planes_used(&mut self, planes: Vec<Rectangle<i32, Physical>>) {
        self.planes = planes;
    }

    /// The pointer's reach with its hotspot at `at`.
    fn reach_at(&self, at: Point<i32, Physical>) -> Option<Rectangle<i32, Physical>> {
        self.reach.map(|r| Rectangle::new(r.loc + at, r.size))
    }

    /// Whether the pointer with its hotspot at `at` lies over what the last
    /// frame put on a plane: it moves in a frame, which takes that off.
    pub(in crate::backend::udev) fn over_plane(&self, at: Point<i32, Physical>) -> bool {
        self.reach_at(at).is_some_and(|r| self.planes.iter().any(|p| p.overlaps(r)))
    }

    /// The flags of a frame with the pointer's hotspot at `at` over
    /// `windows` (their surfaces' rectangles): no overlay plane while it is
    /// over one of them.
    pub(in crate::backend::udev) fn flags(&self, at: Point<i32, Physical>, windows: &[Rectangle<i32, Physical>]) -> FrameFlags {
        flags(self.reach_at(at), windows)
    }
}

/// Where the surfaces of the windows on `output` lie among `composed` at
/// `scale`: what could go on an overlay plane.
pub(in crate::backend::udev) fn window_rects(composed: &[Composed<'_>], windows: &WindowManager, output: &Output, scale: Scale<f64>) -> Vec<Rectangle<i32, Physical>> {
    let mut ids: Vec<Id> = Vec::new();
    for window in windows.windows_on(output) {
        let Some(root) = window.wl_surface() else { continue };
        with_surface_tree_downward(&root, (), |_, _, _| TraversalAction::DoChildren(()), |surface, _, _| ids.push(Id::from_wayland_resource(surface)), |_, _, _| true);
    }
    composed.iter().filter(|e| ids.contains(e.id())).map(|e| e.geometry(scale)).collect()
}

/// The flags of a frame whose pointer reaches over `reach` (`None`: no
/// pointer on the monitor) with windows' surfaces at `windows`.
fn flags(reach: Option<Rectangle<i32, Physical>>, windows: &[Rectangle<i32, Physical>]) -> FrameFlags {
    match reach {
        Some(r) if windows.iter().any(|w| w.overlaps(r)) => FrameFlags::DEFAULT - FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT,
        _ => FrameFlags::DEFAULT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn at(x: i32, y: i32) -> Point<i32, Physical> {
        (x, y).into()
    }

    #[test]
    fn a_window_under_the_pointer_gets_no_overlay_plane() {
        let window = r(100, 100, 800, 600);
        assert_eq!(flags(Some(r(500, 400, 54, 54)), &[window]), FrameFlags::DEFAULT - FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT);
        assert!(flags(Some(r(500, 400, 54, 54)), &[window]).contains(FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT), "the cursor keeps its plane");
        assert_eq!(flags(Some(r(1000, 400, 54, 54)), &[window]), FrameFlags::DEFAULT, "beside it");
        assert_eq!(flags(None, &[window]), FrameFlags::DEFAULT, "no pointer on this monitor");
        assert_eq!(flags(Some(r(80, 80, 54, 54)), &[window]), FrameFlags::DEFAULT - FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT, "the arrow's tip over its corner");
    }

    #[test]
    fn the_reach_follows_the_hotspot() {
        let mut p = PointerOverPlanes::default();
        // The arrow drawn with its hotspot at (500, 400), reaching 54 px right and down.
        p.pointer_drawn(at(500, 400), Some(r(497, 398, 54, 54)));
        p.planes_used(vec![r(1000, 0, 800, 600)]);
        assert!(!p.over_plane(at(500, 400)));
        assert!(p.over_plane(at(1001, 10)), "moved onto the window on the plane");
        assert!(p.over_plane(at(960, 10)), "its arrow reaches onto it");
        assert!(!p.over_plane(at(940, 10)));
        assert_eq!(p.flags(at(1100, 100), &[r(1000, 0, 800, 600)]), FrameFlags::DEFAULT - FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT);
    }

    #[test]
    fn nothing_on_a_plane_or_no_pointer_keeps_nothing_off() {
        let mut p = PointerOverPlanes::default();
        p.pointer_drawn(at(10, 10), Some(r(10, 10, 54, 54)));
        assert!(!p.over_plane(at(500, 500)), "no plane in use");
        p.pointer_drawn(at(10, 10), None);
        p.planes_used(vec![r(0, 0, 800, 600)]);
        assert!(!p.over_plane(at(10, 10)), "no pointer on this monitor");
        assert_eq!(p.flags(at(10, 10), &[r(0, 0, 800, 600)]), FrameFlags::DEFAULT);
    }
}
