// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own pointers: the arrow, the screenshot picker's crosshair and
//! the double arrows over an edge a window is resized from.

use std::borrow::Cow;

/// Logical size of every pointer.
pub const CURSOR_SIZE: f32 = 24.0;
/// Where the arrow points.
pub const CURSOR_HOTSPOT: (f32, f32) = (5.0, 3.0);

/// A pointer NovaOS draws itself, in a [`CURSOR_SIZE`] square.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pointer {
    Arrow,
    /// Picking an area for a screenshot.
    Crosshair,
    /// Left and right: a window's side edges.
    ResizeEw,
    /// Up and down: its top and bottom edges.
    ResizeNs,
    /// Its top-left and bottom-right corners.
    ResizeNwse,
    /// Its top-right and bottom-left corners.
    ResizeNesw,
}

/// The arrow as macOS draws it: black, a white rim and a soft shadow.
const ARROW_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><filter id="s" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="0.5" stdDeviation="0.5" flood-color="#000" flood-opacity=".35"/></filter></defs><path d="M5 3v15.6l4.1-3.7 2.9 6.4 2.6-1.2-2.9-6.3h5.6z" fill="#000000" stroke="#ffffff" stroke-width="2.4" stroke-linejoin="round" paint-order="stroke" filter="url(#s)"/></svg>"##;

const CROSSHAIR_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g stroke-linecap="round"><path d="M12 1.5v7.5M12 15v7.5M1.5 12H9M15 12h7.5" stroke="#1b1d2e" stroke-opacity=".75" stroke-width="3"/><path d="M12 1.5v7.5M12 15v7.5M1.5 12H9M15 12h7.5" stroke="#ffffff" stroke-width="1.3"/></g><circle cx="12" cy="12" r="1.1" fill="#ffffff" stroke="#1b1d2e" stroke-opacity=".75" stroke-width=".8"/></svg>"##;

/// A left–right double arrow as macOS draws its resize cursors: black,
/// a thin shaft between wide arrowheads, a white rim and a soft shadow;
/// turned by `deg` (clockwise) about the middle.
fn double_arrow(deg: i32) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><filter id="s" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="0.5" stdDeviation="0.5" flood-color="#000" flood-opacity=".35"/></filter></defs><path d="M3 12 8.2 6.8v4.1h7.6V6.8L21 12l-5.2 5.2v-4.1H8.2v4.1z" fill="#000000" stroke="#ffffff" stroke-width="2.4" stroke-linejoin="round" paint-order="stroke" filter="url(#s)" transform="rotate({deg} 12 12)"/></svg>"##
    )
}

impl Pointer {
    /// The pointer NovaOS draws for a cursor's CSS name (`ew-resize`,
    /// `crosshair`): its own pictures for these, the arrow for the rest.
    pub fn named(name: &str) -> Self {
        match name {
            "e-resize" | "w-resize" | "ew-resize" | "col-resize" => Pointer::ResizeEw,
            "n-resize" | "s-resize" | "ns-resize" | "row-resize" => Pointer::ResizeNs,
            "nw-resize" | "se-resize" | "nwse-resize" => Pointer::ResizeNwse,
            "ne-resize" | "sw-resize" | "nesw-resize" => Pointer::ResizeNesw,
            "crosshair" => Pointer::Crosshair,
            _ => Pointer::Arrow,
        }
    }

    /// The point that clicks, in logical px from the top left corner.
    pub fn hotspot(self) -> (f32, f32) {
        match self {
            Pointer::Arrow => CURSOR_HOTSPOT,
            _ => (12.0, 12.0),
        }
    }

    pub fn svg(self) -> Cow<'static, str> {
        match self {
            Pointer::Arrow => ARROW_SVG.into(),
            Pointer::Crosshair => CROSSHAIR_SVG.into(),
            Pointer::ResizeEw => double_arrow(0).into(),
            Pointer::ResizeNs => double_arrow(90).into(),
            Pointer::ResizeNwse => double_arrow(45).into(),
            Pointer::ResizeNesw => double_arrow(-45).into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::svg_pixmap;

    /// Alpha of a pointer drawn at 2× at a logical point.
    fn alpha(p: Pointer, (x, y): (f32, f32)) -> u8 {
        let px = 48;
        let pixels = svg_pixmap(&p.svg(), px).take();
        pixels[(((y * 2.0) as u32 * px + (x * 2.0) as u32) * 4 + 3) as usize]
    }

    #[test]
    fn resize_arrows_point_both_ways_along_their_edge() {
        // Arrowheads on both sides of the hotspot, nothing across.
        assert_eq!(alpha(Pointer::ResizeEw, (4.0, 12.0)), 255);
        assert_eq!(alpha(Pointer::ResizeEw, (20.0, 12.0)), 255);
        assert_eq!(alpha(Pointer::ResizeEw, (12.0, 4.0)), 0);
        assert_eq!(alpha(Pointer::ResizeNs, (12.0, 4.0)), 255);
        assert_eq!(alpha(Pointer::ResizeNs, (12.0, 20.0)), 255);
        assert_eq!(alpha(Pointer::ResizeNs, (4.0, 12.0)), 0);
        assert_eq!(alpha(Pointer::ResizeNwse, (6.5, 6.5)), 255);
        assert_eq!(alpha(Pointer::ResizeNwse, (17.5, 17.5)), 255);
        assert_eq!(alpha(Pointer::ResizeNwse, (17.5, 6.5)), 0);
        assert_eq!(alpha(Pointer::ResizeNesw, (17.5, 6.5)), 255);
        assert_eq!(alpha(Pointer::ResizeNesw, (6.5, 17.5)), 255);
        assert_eq!(alpha(Pointer::ResizeNesw, (6.5, 6.5)), 0);
        for p in [Pointer::ResizeEw, Pointer::ResizeNs, Pointer::ResizeNwse, Pointer::ResizeNesw] {
            assert_eq!(alpha(p, p.hotspot()), 255, "{p:?} is solid at its hotspot");
        }
    }

    #[test]
    fn a_cursor_name_is_drawn_as_novaos_draws_it() {
        // The CSS names the server sends (`Cursor::Named`); NovaOS draws
        // the same picture for them (`nova-comp` `render::cursor::drawn`).
        for (names, want) in [
            (&["e-resize", "w-resize", "ew-resize", "col-resize"][..], Pointer::ResizeEw),
            (&["n-resize", "s-resize", "ns-resize", "row-resize"], Pointer::ResizeNs),
            (&["nw-resize", "se-resize", "nwse-resize"], Pointer::ResizeNwse),
            (&["ne-resize", "sw-resize", "nesw-resize"], Pointer::ResizeNesw),
            (&["crosshair"], Pointer::Crosshair),
            (&["default", "pointer", "text", "wait", "no-such-name", ""], Pointer::Arrow),
        ] {
            for name in names {
                assert_eq!(Pointer::named(name), want, "{name:?}");
            }
        }
    }

    #[test]
    fn the_arrow_points_from_its_hotspot_down_and_right() {
        let (hx, hy) = Pointer::Arrow.hotspot();
        assert_eq!(alpha(Pointer::Arrow, (hx + 1.0, hy + 2.0)), 255);
        assert_eq!(alpha(Pointer::Arrow, (hx - 3.0, hy + 2.0)), 0);
        assert_eq!(alpha(Pointer::Arrow, (23.5, 0.0)), 0);
    }
}

