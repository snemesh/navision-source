// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What covers a surface of the desktop's layers (wlr-layer-shell bottom
//! and background), and what it covers.
//!
//! Desktop widgets under windows hear no frame callbacks: such a surface
//! is covered on an output when the windows' frames there (title bars
//! with them) fill all of what it takes the pointer — its input region,
//! which for a widget surface is the widgets themselves (`nova-monitor
//! --widgets` spans the whole output, mostly see-through, so the render
//! alone never skips it: the top bar's strip of it shows). A surface
//! without an input region, or with an empty one, is never covered: what
//! it draws is unknown. Read with the windows'
//! ([`super::occlusion::covered_on`]) in `handlers::presentation`.
//!
//! One over the whole output hides NovaOS's wallpaper there
//! ([`hides_wallpaper`]) — a foreign wallpaper — but widgets do not: they
//! take the pointer only in part and say nothing is opaque.

use super::occlusion::filled;
use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle},
    wayland::compositor::{with_states, RectangleKind, RegionAttributes, SurfaceAttributes},
};

/// Whether layer surface `surface`, at `at` in the shared space, lies
/// under `windows`, the frames of the windows over it (see the module).
pub(crate) fn layer_covered(surface: &WlSurface, at: (i32, i32), windows: &[Rectangle<i32, Logical>]) -> bool {
    let region = with_states(surface, |s| s.cached_state.get::<SurfaceAttributes>().current().input_region.clone());
    covered(region.as_ref(), at, windows)
}

/// The whole pixels inside `r`.
pub(crate) fn within(r: nova_core::Rect) -> Rectangle<i32, Logical> {
    let (x, y) = (r.x.ceil() as i32, r.y.ceil() as i32);
    let (w, h) = (((r.x + r.w).floor() as i32 - x).max(0), ((r.y + r.h).floor() as i32 - y).max(0));
    Rectangle::new((x, y).into(), (w, h).into())
}

/// Whether layer surface `surface`, which lies over all of its output's
/// `screen` (map-local, the surface at `at`), hides NovaOS's wallpaper:
/// it says it is opaque all over, or it does not say it takes the pointer
/// only in part (a foreign wallpaper takes it all, or none).
pub(crate) fn hides_wallpaper(surface: &WlSurface, at: (i32, i32), screen: Rectangle<i32, Logical>) -> bool {
    let (opaque, input) = with_states(surface, |s| {
        let mut attrs = s.cached_state.get::<SurfaceAttributes>();
        let now = attrs.current();
        (now.opaque_region.clone(), now.input_region.clone())
    });
    hides(opaque.as_ref(), input.as_ref(), at, screen)
}

fn hides(opaque: Option<&RegionAttributes>, input: Option<&RegionAttributes>, at: (i32, i32), screen: Rectangle<i32, Logical>) -> bool {
    let all = |r: &RegionAttributes| {
        let parts = r.rects.iter().filter(|(kind, _)| matches!(kind, RectangleKind::Add));
        let subtracts = r.rects.iter().any(|(kind, _)| matches!(kind, RectangleKind::Subtract));
        !subtracts && filled(screen, parts.map(|(_, p)| Rectangle::new((p.loc.x + at.0, p.loc.y + at.1).into(), p.size)))
    };
    let partly = |r: &RegionAttributes| r.rects.iter().any(|(kind, _)| matches!(kind, RectangleKind::Add)) && !all(r);
    opaque.is_some_and(all) || !input.is_some_and(partly)
}

/// Whether `windows` fill every rect a surface at `at` adds to its input
/// `region`; never without a region or with nothing in it.
fn covered(region: Option<&RegionAttributes>, at: (i32, i32), windows: &[Rectangle<i32, Logical>]) -> bool {
    let Some(region) = region else { return false };
    let mut parts = region.rects.iter().filter(|(kind, _)| matches!(kind, RectangleKind::Add)).map(|(_, r)| *r).peekable();
    parts.peek().is_some() && parts.all(|r| filled(Rectangle::new((r.loc.x + at.0, r.loc.y + at.1).into(), r.size), windows.iter().copied()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn region(rects: &[Rectangle<i32, Logical>]) -> RegionAttributes {
        RegionAttributes { rects: rects.iter().map(|r| (RectangleKind::Add, *r)).collect() }
    }

    #[test]
    fn widgets_are_covered_only_when_windows_fill_all_of_them() {
        let widgets = region(&[rect(40, 80, 340, 170), rect(40, 270, 170, 170)]);
        let maximized = rect(12, 50, 1896, 934);
        assert!(covered(Some(&widgets), (0, 0), &[maximized]));
        assert!(!covered(Some(&widgets), (0, 0), &[rect(300, 0, 1620, 1080)]), "part of one widget shows");
        assert!(!covered(Some(&widgets), (0, 0), &[]));
        assert!(!covered(Some(&widgets), (1920, 0), &[maximized]), "on the second output, past the window");
    }

    #[test]
    fn widgets_leave_the_wallpaper_and_a_foreign_wallpaper_hides_it() {
        let screen = rect(0, 0, 1920, 1080);
        let widgets = region(&[rect(32, 72, 180, 180)]);
        assert!(!hides(None, Some(&widgets), (0, 0), screen), "widgets");
        assert!(hides(None, Some(&region(&[])), (0, 0), screen), "takes no pointer: swaybg");
        assert!(hides(None, None, (0, 0), screen), "takes all of it");
        assert!(hides(Some(&region(&[screen])), Some(&widgets), (0, 0), screen), "opaque all over");
    }

    #[test]
    fn frames_count_by_the_whole_pixels_inside_them() {
        assert_eq!(within(nova_core::Rect::new(12.5, 50.0, 100.0, 40.4)), rect(13, 50, 99, 40));
    }

    #[test]
    fn a_surface_that_does_not_say_where_it_draws_is_never_covered() {
        assert!(!covered(None, (0, 0), &[rect(0, 0, 1920, 1080)]));
        assert!(!covered(Some(&region(&[])), (0, 0), &[rect(0, 0, 1920, 1080)]));
    }
}
