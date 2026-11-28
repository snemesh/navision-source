// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Wayland app's drag icon (wl_data_device.start_drag): kept from the
//! start of its drag to the drop, moved by the offsets the app attaches it
//! with, drawn under the pointer and told when to draw its next frame, like
//! the pointer itself. (X11 drag icons are override-redirect windows:
//! `render::x11_overlays`.)

use crate::render::NovaElement;
use smithay::{
    backend::renderer::{
        element::{surface::render_elements_from_surface_tree, Kind},
        gles::GlesRenderer,
    },
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    utils::{Logical, Point, Scale},
    wayland::compositor::{with_states, SurfaceAttributes},
};

pub struct DndIcon {
    surface: WlSurface,
    /// Where its top left is from the pointer: the sum of its offsets.
    offset: Point<i32, Logical>,
}

impl DndIcon {
    pub fn new(surface: WlSurface) -> Self {
        Self { surface, offset: Point::default() }
    }

    pub fn surface(&self) -> &WlSurface {
        &self.surface
    }

    /// The icon committed: the offset it was attached with moves it.
    pub fn committed(&mut self) {
        let delta = with_states(&self.surface, |s| s.cached_state.get::<SurfaceAttributes>().current().buffer_delta.take());
        self.offset = add(self.offset, delta);
    }

    /// The icon with the pointer at `pointer` (in the picture's logical
    /// coordinates). First element = topmost.
    pub fn elements(&self, renderer: &mut GlesRenderer, pointer: Point<f64, Logical>, scale: f64) -> Vec<NovaElement> {
        if !self.surface.is_alive() {
            return Vec::new();
        }
        let loc = (pointer + self.offset.to_f64()).to_physical(scale).to_i32_round();
        render_elements_from_surface_tree(renderer, &self.surface, loc, Scale::from(scale), 1.0, Kind::Unspecified)
    }
}

fn add(at: Point<i32, Logical>, delta: Option<Point<i32, Logical>>) -> Point<i32, Logical> {
    delta.map_or(at, |d| at + d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_add_up() {
        let at = add(Point::default(), Some((-16, -16).into()));
        assert_eq!(add(at, Some((4, 0).into())), (-12, -16).into());
        assert_eq!(add(at, None), at, "a commit without an offset leaves it");
    }
}
