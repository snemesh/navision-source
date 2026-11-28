// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How far a window takes the pointer past its window geometry: a client
//! that draws its own frame (Chromium, Electron, GTK) is resized from a
//! margin of its shadow, which its input region covers. Clicks there are
//! the client's, not those of NovaOS's chrome or a window below.

use nova_core::Rect;
use smithay::{
    desktop::Window,
    utils::{Logical, Rectangle},
    wayland::{
        compositor::{with_states, RectangleKind, RegionAttributes, SurfaceAttributes},
        seat::WaylandFocus,
    },
};

/// Where `w`, its geometry at `frame`, takes the pointer: `frame` and the
/// margins past it its input region covers.
pub fn input_rect(frame: Rect, w: &Window) -> Rect {
    let [left, top, right, bottom] = input_margins(w);
    Rect::new(frame.x - left, frame.y - top, frame.w + left + right, frame.h + top + bottom)
}

/// Left, top, right and bottom margins past `w`'s geometry where it takes
/// the pointer; zero for a window that takes it only inside.
fn input_margins(w: &Window) -> [f32; 4] {
    let Some(surface) = w.wl_surface() else { return [0.0; 4] };
    let region = with_states(&surface, |s| s.cached_state.get::<SurfaceAttributes>().current().input_region.clone());
    margins(w.geometry(), w.bbox(), region.as_ref()).map(|m| m as f32)
}

/// The margins of the part of `bbox` (the surface) its input region
/// covers, all of it without one, past `geo`.
fn margins(geo: Rectangle<i32, Logical>, bbox: Rectangle<i32, Logical>, region: Option<&RegionAttributes>) -> [i32; 4] {
    let added = region.map(|r| {
        r.rects
            .iter()
            .filter(|(kind, _)| matches!(kind, RectangleKind::Add))
            .map(|(_, rect)| *rect)
            .reduce(|a, b| a.merge(b))
    });
    let input = match added {
        None => Some(bbox),
        Some(None) => None,
        Some(Some(rect)) => rect.intersection(bbox),
    };
    let Some(input) = input else { return [0; 4] };
    [
        geo.loc.x - input.loc.x,
        geo.loc.y - input.loc.y,
        (input.loc.x + input.size.w) - (geo.loc.x + geo.size.w),
        (input.loc.y + input.size.h) - (geo.loc.y + geo.size.h),
    ]
    .map(|m| m.max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn region(rects: &[(RectangleKind, Rectangle<i32, Logical>)]) -> RegionAttributes {
        RegionAttributes { rects: rects.to_vec() }
    }

    #[test]
    fn claude_desktop_takes_the_pointer_ten_px_into_its_shadow() {
        // As measured: a 1138×607 window at 16, 10 on a 1170×649 surface,
        // its input region 10 px wider on every side.
        let geo = rect(16, 10, 1138, 607);
        let input = region(&[(RectangleKind::Add, rect(6, 0, 1158, 627))]);
        assert_eq!(margins(geo, rect(0, 0, 1170, 649), Some(&input)), [10, 10, 10, 10]);
    }

    #[test]
    fn without_an_input_region_the_whole_surface_takes_it() {
        assert_eq!(margins(rect(16, 10, 100, 50), rect(0, 0, 132, 92), None), [16, 10, 16, 32]);
        assert_eq!(margins(rect(0, 0, 100, 50), rect(0, 0, 100, 50), None), [0; 4], "no shadow, nothing past it");
    }

    #[test]
    fn an_input_region_reaches_no_further_than_the_surface() {
        let geo = rect(16, 10, 100, 50);
        let huge = region(&[(RectangleKind::Add, rect(-1000, -1000, 5000, 5000))]);
        assert_eq!(margins(geo, rect(0, 0, 132, 92), Some(&huge)), [16, 10, 16, 32]);
        let empty = region(&[]);
        assert_eq!(margins(geo, rect(0, 0, 132, 92), Some(&empty)), [0; 4], "an empty region takes nothing");
        let inside = region(&[(RectangleKind::Add, rect(20, 20, 10, 10))]);
        assert_eq!(margins(geo, rect(0, 0, 132, 92), Some(&inside)), [0; 4]);
    }
}
