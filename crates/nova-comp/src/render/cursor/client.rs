// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A client's cursor surface as the DRM cursor plane takes it: ARGB8888,
//! one buffer pixel per screen pixel.
//!
//! Smithay puts a cursor on the plane only by copying its pixels as they
//! are (`copy_element_to_cursor_bo` in `drm/compositor`): no crop, no
//! scale, the plane's format. A client that draws its cursor at a whole
//! buffer scale (Xwayland's 1, GTK 3's 1 or 2) never matches a fractional
//! output scale — 24 px at 1.5 shows as 36 — so it would always be drawn
//! into the picture. Here its shm pixels are resampled once per commit to
//! the size they show at, as wlroots' and KWin's software cursor paths do
//! before handing a cursor to the plane, and the plane takes them.

use nova_render::POINTER_FORMAT;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::memory::MemoryRenderBuffer,
            utils::{with_renderer_surface_state, CommitCounter},
        },
    },
    reexports::wayland_server::{backend::ObjectId, protocol::wl_surface::WlSurface, Resource},
    utils::{Logical, Size, Transform},
    wayland::{
        compositor::get_children,
        shm::{shm_format_to_fourcc, with_buffer_contents},
    },
};

/// The largest cursor, a side in screen pixels, made ready for the plane.
/// No DRM driver offers a bigger cursor plane (amdgpu DCN and i915 offer
/// 256, older ones 64), so a bigger one is drawn into the picture anyway
/// and resampling it would be work for nothing; a client that commits a
/// huge cursor gets the GPU's drawing, as before, not a big allocation
/// here.
const PLANE_MAX_PX: i32 = 256;

/// The last client cursor made ready, kept until its surface commits
/// again or the scale changes: one entry, since there is one pointer.
#[derive(Default)]
pub struct ClientCursor {
    kept: Option<Ready>,
}

struct Ready {
    surface: ObjectId,
    commit: CommitCounter,
    px: (i32, i32),
    buf: MemoryRenderBuffer,
}

impl ClientCursor {
    /// `surface`'s pixels at `scale`, with its size in logical px; `None`
    /// when it cannot be made ready (not shm, transformed, with
    /// subsurfaces, too big): it is then drawn as a surface.
    pub fn buffer(&mut self, surface: &WlSurface, scale: f64) -> Option<(MemoryRenderBuffer, Size<i32, Logical>)> {
        if !get_children(surface).is_empty() {
            return None;
        }
        let (commit, view, buffer, buffer_scale, transform) = with_renderer_surface_state(surface, |s| {
            Some((s.current_commit(), s.view()?, s.buffer()?.clone(), s.buffer_scale(), s.buffer_transform()))
        })??;
        if transform != Transform::Normal {
            return None;
        }
        let px = shown_px(view.dst, scale);
        if px.0 > PLANE_MAX_PX || px.1 > PLANE_MAX_PX || px.0 < 1 || px.1 < 1 {
            return None;
        }
        if let Some(r) = &self.kept {
            if r.surface == surface.id() && r.commit == commit && r.px == px {
                return Some((r.buf.clone(), view.dst));
            }
        }
        let b = buffer_scale as f64;
        let crop = Crop { x: view.src.loc.x * b, y: view.src.loc.y * b, w: view.src.size.w * b, h: view.src.size.h * b };
        let pixels = with_buffer_contents(&buffer, |ptr, len, data| {
            let format = shm_format_to_fourcc(data.format)?;
            let bytes = (data.stride as usize).checked_mul(data.height as usize)?;
            let end = (data.offset as usize).checked_add(bytes)?;
            if end > len {
                return None;
            }
            // SAFETY: smithay maps the pool for `len` bytes while this runs,
            // and the range was checked to lie within it.
            let mem = unsafe { std::slice::from_raw_parts(ptr.add(data.offset as usize), bytes) };
            let src = Shm { mem, format, width: data.width, height: data.height, stride: data.stride };
            resample(&src, crop, px)
        })
        .ok()??;
        let buf = MemoryRenderBuffer::from_slice(&pixels, POINTER_FORMAT, px, 1, Transform::Normal, None);
        self.kept = Some(Ready { surface: surface.id(), commit, px, buf: buf.clone() });
        Some((buf, view.dst))
    }
}

/// How many screen pixels a cursor `size` logical px wide covers at
/// `scale`, placed on a whole pixel (the pointer is snapped to one).
pub fn shown_px(size: Size<i32, Logical>, scale: f64) -> (i32, i32) {
    ((size.w as f64 * scale).round() as i32, (size.h as f64 * scale).round() as i32)
}

/// A client's shm pixels.
struct Shm<'a> {
    mem: &'a [u8],
    format: Fourcc,
    width: i32,
    height: i32,
    stride: i32,
}

/// The part of the buffer the surface shows, in buffer pixels.
#[derive(Debug, Clone, Copy)]
struct Crop {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// `crop` of `src` resampled to `out` pixels in [`POINTER_FORMAT`];
/// `None` for a format a cursor is not drawn in or a crop off the buffer
/// (a viewport source Smithay refused with out_of_buffer). Bilinear on
/// premultiplied pixels (wl_shm's are), sampling pixel centres; a 1:1 crop
/// copies the pixels exactly.
fn resample(src: &Shm, crop: Crop, out: (i32, i32)) -> Option<Vec<u8>> {
    // Byte offsets of B, G, R and A in a pixel, and whether alpha is real.
    let (order, alpha) = match src.format {
        Fourcc::Argb8888 => ([0, 1, 2, 3], true),
        Fourcc::Xrgb8888 => ([0, 1, 2, 3], false),
        Fourcc::Abgr8888 => ([2, 1, 0, 3], true),
        Fourcc::Xbgr8888 => ([2, 1, 0, 3], false),
        _ => return None,
    };
    if src.width < 1 || src.height < 1 || (src.stride as i64) < src.width as i64 * 4 || src.mem.len() < src.stride as usize * src.height as usize {
        return None;
    }
    let (w, h) = (src.width as f64, src.height as f64);
    if !(crop.x < w && crop.y < h && crop.x + crop.w > 0.0 && crop.y + crop.h > 0.0) {
        return None;
    }
    // Samples stay inside the crop: its edge does not bleed in what it hides.
    let (x_lo, y_lo) = (crop.x.floor().max(0.0) as i32, crop.y.floor().max(0.0) as i32);
    let x_hi = ((crop.x + crop.w).ceil() as i32 - 1).clamp(x_lo, src.width - 1);
    let y_hi = ((crop.y + crop.h).ceil() as i32 - 1).clamp(y_lo, src.height - 1);
    let texel = |x: i32, y: i32| -> [f32; 4] {
        let (x, y) = (x.clamp(x_lo, x_hi) as usize, y.clamp(y_lo, y_hi) as usize);
        let p = &src.mem[y * src.stride as usize + x * 4..][..4];
        let a = if alpha { p[order[3]] } else { 255 };
        [p[order[0]] as f32, p[order[1]] as f32, p[order[2]] as f32, a as f32]
    };
    let (ow, oh) = out;
    let mut pixels = Vec::with_capacity(ow as usize * oh as usize * 4);
    for oy in 0..oh {
        let sy = crop.y + (oy as f64 + 0.5) * crop.h / oh as f64 - 0.5;
        let (y0, fy) = (sy.floor() as i32, (sy - sy.floor()) as f32);
        for ox in 0..ow {
            let sx = crop.x + (ox as f64 + 0.5) * crop.w / ow as f64 - 0.5;
            let (x0, fx) = (sx.floor() as i32, (sx - sx.floor()) as f32);
            let (a, b, c, d) = (texel(x0, y0), texel(x0 + 1, y0), texel(x0, y0 + 1), texel(x0 + 1, y0 + 1));
            for i in 0..4 {
                let top = a[i] + (b[i] - a[i]) * fx;
                let bottom = c[i] + (d[i] - c[i]) * fx;
                pixels.push((top + (bottom - top) * fy).round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(w: i32, h: i32) -> Crop {
        Crop { x: 0.0, y: 0.0, w: w as f64, h: h as f64 }
    }

    #[test]
    fn a_cursor_shows_at_the_screen_pixels_of_its_logical_size() {
        assert_eq!(shown_px((24, 24).into(), 1.5), (36, 36), "Xwayland's 24 px cursor at 1.5");
        assert_eq!(shown_px((36, 36).into(), 1.5), (54, 54));
        assert_eq!(shown_px((24, 24).into(), 1.33), (32, 32));
    }

    #[test]
    fn a_one_to_one_cursor_is_copied_exactly() {
        let mem: Vec<u8> = (0..2 * 2 * 4).map(|i| i as u8 * 10).collect();
        let src = Shm { mem: &mem, format: Fourcc::Argb8888, width: 2, height: 2, stride: 8 };
        assert_eq!(resample(&src, whole(2, 2), (2, 2)).unwrap(), mem);
    }

    #[test]
    fn padded_rows_are_skipped() {
        // A stride wider than the row, as cursor themes' buffers often have.
        let mut mem = vec![0u8; 2 * 12];
        mem[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        mem[12..20].copy_from_slice(&[9, 10, 11, 12, 13, 14, 15, 16]);
        let src = Shm { mem: &mem, format: Fourcc::Argb8888, width: 2, height: 2, stride: 12 };
        assert_eq!(resample(&src, whole(2, 2), (2, 2)).unwrap(), (1..=16).collect::<Vec<u8>>());
    }

    #[test]
    fn red_and_blue_are_swapped_from_abgr_and_alpha_filled_for_x_formats() {
        let src = Shm { mem: &[1, 2, 3, 4], format: Fourcc::Abgr8888, width: 1, height: 1, stride: 4 };
        assert_eq!(resample(&src, whole(1, 1), (1, 1)).unwrap(), vec![3, 2, 1, 4]);
        let src = Shm { mem: &[1, 2, 3, 0], format: Fourcc::Xrgb8888, width: 1, height: 1, stride: 4 };
        assert_eq!(resample(&src, whole(1, 1), (1, 1)).unwrap(), vec![1, 2, 3, 255]);
    }

    #[test]
    fn scaling_up_keeps_flat_colour_and_blends_edges() {
        // 2×1: opaque white, then transparent; to 4×1 (the 1.5×-ish case).
        let mem = [255, 255, 255, 255, 0, 0, 0, 0];
        let src = Shm { mem: &mem, format: Fourcc::Argb8888, width: 2, height: 1, stride: 8 };
        let out = resample(&src, whole(2, 1), (4, 1)).unwrap();
        let alpha: Vec<u8> = out.chunks(4).map(|p| p[3]).collect();
        assert_eq!(alpha[0], 255, "the white end stays white");
        assert_eq!(alpha[3], 0, "the clear end stays clear");
        assert!(alpha[1] > alpha[2] && alpha[2] > 0, "the edge between them blends: {alpha:?}");
        // Premultiplied: colour never exceeds alpha.
        assert!(out.chunks(4).all(|p| p[0] <= p[3] && p[2] <= p[3]));
    }

    #[test]
    fn a_crop_takes_only_its_part() {
        // 2×1: blue, then red; the crop shows the red one only.
        let mem = [255, 0, 0, 255, 0, 0, 255, 255];
        let src = Shm { mem: &mem, format: Fourcc::Argb8888, width: 2, height: 1, stride: 8 };
        let crop = Crop { x: 1.0, y: 0.0, w: 1.0, h: 1.0 };
        assert_eq!(resample(&src, crop, (2, 1)).unwrap(), vec![0, 0, 255, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn short_or_strange_buffers_are_refused() {
        let src = Shm { mem: &[0; 4], format: Fourcc::Argb8888, width: 2, height: 2, stride: 8 };
        assert!(resample(&src, whole(2, 2), (2, 2)).is_none(), "fewer bytes than its rows");
        let src = Shm { mem: &[0; 8], format: Fourcc::Rgb565, width: 2, height: 1, stride: 4 };
        assert!(resample(&src, whole(2, 1), (2, 1)).is_none(), "not a format cursors come in");
    }

    #[test]
    fn a_crop_outside_the_buffer_gives_no_picture() {
        // wp_viewport.set_source(500, 0, 16, 16) on a 32×32 buffer: Smithay posts
        // out_of_buffer but keeps the view, and a frame may draw it before the
        // client is gone.
        let mem = vec![255u8; 32 * 32 * 4];
        let src = Shm { mem: &mem, format: Fourcc::Argb8888, width: 32, height: 32, stride: 32 * 4 };
        for crop in [
            Crop { x: 500.0, y: 0.0, w: 16.0, h: 16.0 },
            Crop { x: 0.0, y: 32.0, w: 16.0, h: 16.0 },
            Crop { x: -40.0, y: 0.0, w: 16.0, h: 16.0 },
        ] {
            let got = std::panic::catch_unwind(|| resample(&src, crop, (16, 16)));
            assert!(matches!(got, Ok(None)), "{crop:?}: no picture and no panic, panicked = {}", got.is_err());
        }
        let half = Crop { x: 24.0, y: 0.0, w: 16.0, h: 16.0 };
        assert!(resample(&src, half, (16, 16)).is_some(), "a crop partly on the buffer still draws its part");
    }
}
