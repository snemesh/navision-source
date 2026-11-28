// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Chromium (Chrome, Electron) on a scaled monitor counts part of its tree
//! in device pixels: its window frame and most of the toolbar are in
//! logical pixels, but the web page and some views report AT-SPI extents
//! ×scale, position and size alike. Seen at ×1.5: a page of 1138×464
//! logical pixels came as 1707×696, and its field was placed 50 % off.
//!
//! [`DevicePixels`] tells such an element by its parent: in logical pixels
//! it would stick out of the parent, divided by the scale it fits. Its
//! descendants count the same way. Only for Chromium's toolkit — elsewhere
//! an element out of its parent is scrolled away, not scaled.

use super::element::Rect;

/// The toolkit name Chromium and Electron give their app root
/// (`org.a11y.atspi.Application.ToolkitName`).
const CHROMIUM: &str = "Chromium";
/// Scales this close to 1 are 1: device and logical pixels agree.
const UNSCALED: f64 = 1.01;
/// Rounding of extents, a border: this much out of the parent is still in.
const SLACK: f64 = 2.0;

/// Undoes the device pixels of a Chromium tree on a monitor at `scale`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DevicePixels {
    scale: f64,
}

impl DevicePixels {
    /// For an app of `toolkit` on a monitor at `scale`; `None` when nothing
    /// is to be undone.
    pub fn new(toolkit: Option<&str>, scale: f64) -> Option<Self> {
        (toolkit == Some(CHROMIUM) && scale > UNSCALED).then_some(Self { scale })
    }

    /// `bounds` of an element in logical pixels, and whether it counted in
    /// device pixels; `parent`: its parent's bounds (logical already) and
    /// whether the parent counted in device pixels.
    pub fn undo(&self, bounds: Rect, parent: Option<(Rect, bool)>) -> (Rect, bool) {
        let s = self.scale;
        let scaled = Rect::new(bounds.x / s, bounds.y / s, bounds.w / s, bounds.h / s);
        match parent {
            Some((_, true)) => (scaled, true),
            Some((p, false)) if !within(&bounds, &p) && within(&scaled, &p) => (scaled, true),
            _ => (bounds, false),
        }
    }
}

/// `r` lies in `outer`, give or take [`SLACK`].
fn within(r: &Rect, outer: &Rect) -> bool {
    r.x >= outer.x - SLACK && r.y >= outer.y - SLACK && r.x + r.w <= outer.x + outer.w + SLACK && r.y + r.h <= outer.y + outer.h + SLACK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chromium_on_a_scaled_monitor() {
        assert!(DevicePixels::new(Some("Chromium"), 1.5).is_some());
        assert!(DevicePixels::new(Some("Chromium"), 1.0).is_none(), "nothing to undo at ×1");
        assert!(DevicePixels::new(Some("GTK"), 1.5).is_none(), "GTK counts in logical pixels");
        assert!(DevicePixels::new(None, 2.0).is_none());
    }

    #[test]
    fn the_page_and_what_is_in_it_are_divided() {
        // Chromium at ×1.5 in a headless NovaOS (check-a11y at --scale 1.5):
        // the frame is the surface, the page came ×1.5.
        let d = DevicePixels::new(Some("Chromium"), 1.5).unwrap();
        let frame = Rect::new(0.0, 0.0, 1170.0, 649.0);
        let (page, device) = d.undo(Rect::new(24.0, 229.5, 1707.0, 696.0), Some((frame, false)));
        assert_eq!((page, device), (Rect::new(16.0, 153.0, 1138.0, 464.0), true));
        let (field, device) = d.undo(Rect::new(36.0, 328.5, 277.5, 33.0), Some((page, true)));
        assert_eq!((field, device), (Rect::new(24.0, 219.0, 185.0, 22.0), true), "inside the page: device pixels too");
    }

    #[test]
    fn a_view_in_device_pixels_among_logical_ones() {
        // The reload button's section came 51×51 in a toolbar of 46 logical
        // pixels, next to Back and Forward at 34×34.
        let d = DevicePixels::new(Some("Chromium"), 1.5).unwrap();
        let toolbar = Rect::new(16.0, 50.0, 1138.0, 46.0);
        assert_eq!(d.undo(Rect::new(135.0, 84.0, 51.0, 51.0), Some((toolbar, false))), (Rect::new(90.0, 56.0, 34.0, 34.0), true));
        let back = Rect::new(18.0, 56.0, 34.0, 34.0);
        assert_eq!(d.undo(back, Some((toolbar, false))), (back, false), "a button that fits stays as it is");
    }

    #[test]
    fn what_fits_neither_way_stays() {
        let d = DevicePixels::new(Some("Chromium"), 1.5).unwrap();
        let list = Rect::new(0.0, 100.0, 500.0, 300.0);
        let far = Rect::new(0.0, 2000.0, 500.0, 30.0);
        assert_eq!(d.undo(far, Some((list, false))), (far, false), "scrolled far away");
        assert_eq!(d.undo(far, None), (far, false), "the toplevel itself: Place deals with it");
    }
}
