// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A program's own cursor picture (a cursor surface: GTK 3, Chromium,
//! foot and Electron draw theirs) for the client's cursor: the surface's
//! shm pixels as one bitmap, read as `render::cursor::client` reads them
//! for the cursor plane. The bitmap is kept until the surface commits
//! again: its hash is made once per picture, not once per frame.

use super::scene::Pointer;
use nova_paint::Bitmap;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::utils::{with_renderer_surface_state, CommitCounter},
    },
    input::pointer::CursorImageSurfaceData,
    reexports::wayland_server::{backend::ObjectId, protocol::wl_surface::WlSurface, Resource},
    utils::Transform,
    wayland::{
        compositor::{get_children, with_states},
        shm::{shm_format_to_fourcc, with_buffer_contents},
    },
};

/// The largest picture taken, a side in buffer pixels: cursors are 24 to
/// 96 px; past this it is the arrow, not a big allocation each commit.
const LARGEST: i32 = 512;

/// The last picture read, until its surface commits again: one entry,
/// since there is one pointer.
#[derive(Default)]
pub(super) struct Pictures {
    kept: Option<Kept>,
}

struct Kept {
    surface: ObjectId,
    commit: CommitCounter,
    bitmap: Bitmap,
    scale: i32,
}

impl Pictures {
    /// `surface` as the client's cursor; `None` when it cannot be (no
    /// buffer, not shm, transformed, with subsurfaces, too big): the arrow then.
    pub fn of(&mut self, surface: &WlSurface) -> Option<Pointer> {
        if !get_children(surface).is_empty() {
            return None;
        }
        let (commit, buffer, scale, transform) =
            with_renderer_surface_state(surface, |s| Some((s.current_commit(), s.buffer()?.clone(), s.buffer_scale(), s.buffer_transform())))??;
        if transform != Transform::Normal || scale < 1 {
            return None;
        }
        // Logical px of the surface, as `wl_pointer.set_cursor` gives it.
        let hotspot = with_states(surface, |s| s.data_map.get::<CursorImageSurfaceData>().and_then(|d| d.lock().ok().map(|d| d.hotspot))).unwrap_or_default();
        let hotspot = ((hotspot.x.max(0) * scale) as u32, (hotspot.y.max(0) * scale) as u32);
        if let Some(k) = self.kept.as_ref().filter(|k| k.surface == surface.id() && k.commit == commit) {
            return Some(Pointer::Picture { bitmap: k.bitmap.clone(), hotspot, scale: f64::from(k.scale) });
        }
        let bitmap = with_buffer_contents(&buffer, |ptr, len, data| {
            let format = shm_format_to_fourcc(data.format)?;
            if data.width > LARGEST || data.height > LARGEST {
                return None;
            }
            let bytes = (data.stride as usize).checked_mul(data.height as usize)?;
            let end = (data.offset as usize).checked_add(bytes)?;
            if end > len {
                return None;
            }
            // SAFETY: smithay maps the pool for `len` bytes while this runs,
            // and the range was checked to lie within it.
            let mem = unsafe { std::slice::from_raw_parts(ptr.add(data.offset as usize), bytes) };
            picture(mem, format, data.width, data.height, data.stride)
        })
        .map_err(|err| tracing::trace!(%err, "remote: a cursor surface's buffer is not shm; the arrow goes"))
        .ok()??;
        self.kept = Some(Kept { surface: surface.id(), commit, bitmap: bitmap.clone(), scale });
        Some(Pointer::Picture { bitmap, hotspot, scale: f64::from(scale) })
    }
}

/// `width`×`height` shm pixels of `mem`, rows `stride` apart, as a
/// premultiplied RGBA bitmap (wl_shm's are premultiplied already); `None`
/// for a format cursors do not come in or fewer bytes than the rows.
fn picture(mem: &[u8], format: Fourcc, width: i32, height: i32, stride: i32) -> Option<Bitmap> {
    // Byte offsets of R, G, B and A in a pixel, and whether alpha is real.
    let (order, alpha) = match format {
        Fourcc::Argb8888 => ([2, 1, 0, 3], true),
        Fourcc::Xrgb8888 => ([2, 1, 0, 3], false),
        Fourcc::Abgr8888 => ([0, 1, 2, 3], true),
        Fourcc::Xbgr8888 => ([0, 1, 2, 3], false),
        _ => return None,
    };
    if width < 1 || height < 1 || (stride as i64) < width as i64 * 4 || mem.len() < stride as usize * height as usize {
        return None;
    }
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for row in mem.chunks(stride as usize).take(height as usize) {
        for p in row[..width as usize * 4].as_chunks::<4>().0 {
            rgba.extend_from_slice(&[p[order[0]], p[order[1]], p[order[2]], if alpha { p[order[3]] } else { 255 }]);
        }
    }
    Some(Bitmap::new(width as u32, height as u32, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argb_pixels_become_rgba_with_padded_rows_skipped() {
        // 2×2 ARGB8888 (B, G, R, A in memory), rows 12 bytes apart.
        let mut mem = vec![0u8; 2 * 12];
        mem[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        mem[12..20].copy_from_slice(&[9, 10, 11, 12, 13, 14, 15, 16]);
        let bitmap = picture(&mem, Fourcc::Argb8888, 2, 2, 12).unwrap();
        assert_eq!((bitmap.width, bitmap.height), (2, 2));
        assert_eq!(*bitmap.rgba, [3, 2, 1, 4, 7, 6, 5, 8, 11, 10, 9, 12, 15, 14, 13, 16]);
    }

    #[test]
    fn abgr_is_kept_and_x_formats_are_opaque() {
        assert_eq!(*picture(&[1, 2, 3, 4], Fourcc::Abgr8888, 1, 1, 4).unwrap().rgba, [1, 2, 3, 4]);
        assert_eq!(*picture(&[1, 2, 3, 0], Fourcc::Xrgb8888, 1, 1, 4).unwrap().rgba, [3, 2, 1, 255]);
    }

    #[test]
    fn short_or_strange_buffers_are_refused() {
        assert!(picture(&[0; 4], Fourcc::Argb8888, 2, 2, 8).is_none(), "fewer bytes than its rows");
        assert!(picture(&[0; 8], Fourcc::Rgb565, 2, 1, 4).is_none(), "not a format cursors come in");
        assert!(picture(&[0; 8], Fourcc::Argb8888, 2, 1, 4).is_none(), "a stride shorter than the row");
    }
}
