// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Why the pointer did not go to the DRM cursor plane: Smithay 0.7's
//! conditions (`DrmCompositor::try_assign_cursor_plane` and
//! `copy_element_to_cursor_bo`), asked of our pointer element, for
//! `NOVA_PROFILE`. What passes them all and still stayed off was refused
//! by the kernel's atomic test or the plane's buffer.

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{Kind, RenderElement, UnderlyingStorage},
            gles::GlesRenderer,
        },
    },
    utils::{Physical, Scale, Size, Transform},
    wayland::shm::{shm_format_to_fourcc, with_buffer_contents},
};

/// Why the pointer was drawn into the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Off {
    /// The topmost element is not of kind `Cursor`.
    Kind,
    /// Bigger than the device's cursor plane.
    Size,
    /// Its pixels are cropped, scaled or turned: Smithay only copies them as they are.
    Scaled,
    /// Not in the plane's ARGB8888 (or not shm or memory at all).
    Format,
    /// It passed every check: the atomic test or the plane's buffer failed.
    Kernel,
}

impl Off {
    pub const ALL: [Off; 5] = [Off::Kind, Off::Size, Off::Scaled, Off::Format, Off::Kernel];

    pub fn name(self) -> &'static str {
        match self {
            Off::Kind => "kind",
            Off::Size => "size",
            Off::Scaled => "scaled",
            Off::Format => "format",
            Off::Kernel => "kernel",
        }
    }
}

/// The plane's format: Smithay allocates its cursor buffers so.
const PLANE_FORMAT: Fourcc = Fourcc::Argb8888;

/// Why `pointer` (the frame's topmost element) stayed off a cursor plane
/// of `plane` pixels at `scale`.
pub fn off<E: RenderElement<GlesRenderer>>(renderer: &mut GlesRenderer, pointer: &E, scale: f64, plane: Size<i32, Physical>) -> Off {
    if pointer.kind() != Kind::Cursor {
        return Off::Kind;
    }
    let size = pointer.geometry(Scale::from(scale)).size;
    let src = pointer.src();
    match check(size, plane, (src.loc.x, src.loc.y), (src.size.w, src.size.h), pointer.transform()) {
        Some(off) => off,
        None => match pointer.underlying_storage(renderer).map(|s| format(&s)) {
            Some(Some(PLANE_FORMAT)) => Off::Kernel,
            _ => Off::Format,
        },
    }
}

/// The geometric checks: `size` on screen, `plane` the plane's, the
/// pixels taken from `src_loc` of `src_size` with `transform`.
fn check(size: Size<i32, Physical>, plane: Size<i32, Physical>, src_loc: (f64, f64), src_size: (f64, f64), transform: Transform) -> Option<Off> {
    if size.w > plane.w || size.h > plane.h {
        return Some(Off::Size);
    }
    let unscaled = src_size.0 == size.w as f64 && src_size.1 == size.h as f64;
    if src_loc != (0.0, 0.0) || !unscaled || transform != Transform::Normal {
        return Some(Off::Scaled);
    }
    None
}

fn format(storage: &UnderlyingStorage) -> Option<Fourcc> {
    match storage {
        UnderlyingStorage::Memory(m) => Some(m.format()),
        UnderlyingStorage::Wayland(b) => with_buffer_contents(b, |_, _, d| shm_format_to_fourcc(d.format)).ok().flatten(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLANE: (i32, i32) = (64, 64);

    #[test]
    fn our_arrow_at_one_and_a_half_fits_the_plane() {
        // 36 logical px at 1.5 on a whole pixel: 54 screen px from 54 buffer px.
        assert_eq!(check((54, 54).into(), PLANE.into(), (0.0, 0.0), (54.0, 54.0), Transform::Normal), None);
    }

    #[test]
    fn a_scaled_or_big_cursor_stays_off() {
        assert_eq!(check((36, 36).into(), PLANE.into(), (0.0, 0.0), (24.0, 24.0), Transform::Normal), Some(Off::Scaled), "Xwayland's 24 px at 1.5");
        assert_eq!(check((72, 72).into(), PLANE.into(), (0.0, 0.0), (72.0, 72.0), Transform::Normal), Some(Off::Size), "36 px at 2 on a 64 px plane");
        assert_eq!(check((54, 54).into(), PLANE.into(), (1.0, 0.0), (54.0, 54.0), Transform::Normal), Some(Off::Scaled), "cropped");
        assert_eq!(check((54, 54).into(), PLANE.into(), (0.0, 0.0), (54.0, 54.0), Transform::_90), Some(Off::Scaled), "turned");
    }

    #[test]
    fn every_reason_has_a_name() {
        let names: std::collections::HashSet<_> = Off::ALL.iter().map(|o| o.name()).collect();
        assert_eq!(names.len(), Off::ALL.len());
    }
}
