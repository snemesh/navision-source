// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a window's frame redrew, as rectangles of the desktop (logical
//! pixels): the damage its client sent with the commit, placed where the
//! window's content lies. For the waits that count frames by what they
//! changed in a part of the screen ([`super::settle::Settle::filtered`]).
//! Asked only while such a wait is open: other commits pay nothing.

use crate::windows::wm::WindowManager;
use nova_core::{Rect, WindowId};
use smithay::{backend::renderer::utils::with_renderer_surface_state, reexports::wayland_server::protocol::wl_surface::WlSurface};

/// What the commit of `surface` (the toplevel's or a subsurface's) of
/// window `id` redrew. The whole window when that is not known: a
/// subsurface (where it sits in the window is not looked up), a client
/// that sent no damage, a window not placed. The window geometry's own
/// offset in its surface (a client's shadow) is not taken off: tens of
/// pixels, against thresholds of thousands of pixels².
pub(super) fn redrawn(wm: &WindowManager, id: WindowId, surface: &WlSurface, root: bool) -> Vec<Rect> {
    let Some(window) = wm.window(id) else { return Vec::new() };
    let Some(g) = wm.space().element_geometry(window) else { return Vec::new() };
    let whole = Rect::new(g.loc.x as f32, g.loc.y as f32, g.size.w as f32, g.size.h as f32);
    if !root {
        return vec![whole];
    }
    let damage = with_renderer_surface_state(surface, |s| {
        let latest: Vec<_> = s.damage().raw().next().map(|d| d.copied().collect()).unwrap_or_default();
        let buffer = s.buffer_size().map(|b| (b.w * s.buffer_scale(), b.h * s.buffer_scale()));
        let shown = s.surface_size().map(|v| (v.w, v.h));
        (latest, buffer.zip(shown))
    });
    match damage {
        Some((rects, Some(((bw, bh), (sw, sh))))) if !rects.is_empty() && bw > 0 && bh > 0 => {
            let (fx, fy) = (sw as f32 / bw as f32, sh as f32 / bh as f32);
            rects.iter().map(|r| place(whole, (fx, fy), (r.loc.x, r.loc.y, r.size.w, r.size.h))).collect()
        }
        _ => vec![whole],
    }
}

/// A damage rectangle in buffer pixels `(x, y, w, h)`, scaled by `f` to the
/// surface's logical size and put at the window's place.
fn place(window: Rect, f: (f32, f32), (x, y, w, h): (i32, i32, i32, i32)) -> Rect {
    Rect::new(window.x + x as f32 * f.0, window.y + y as f32 * f.1, w as f32 * f.0, h as f32 * f.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_damage_lands_where_the_window_is_drawn() {
        // A window at 100,50 with a buffer at scale 2: 20,40 in the buffer is 10,20 in the window.
        let w = Rect::new(100.0, 50.0, 800.0, 600.0);
        assert_eq!(place(w, (0.5, 0.5), (20, 40, 200, 100)), Rect::new(110.0, 70.0, 100.0, 50.0));
        assert_eq!(place(w, (1.0, 1.0), (0, 0, 800, 600)), w);
    }
}
