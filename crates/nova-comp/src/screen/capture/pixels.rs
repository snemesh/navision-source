// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pixel bookkeeping of a capture: which physical pixels a logical region
//! covers, and copying read-back rows into a client's buffer.

use smithay::{
    backend::allocator::Fourcc,
    reexports::wayland_server::protocol::wl_shm,
    utils::{Physical, Rectangle, Size},
};

/// The shm formats a capture writes, most wanted first: every client
/// reads XRGB8888 (wlr-screencopy offers only the first), the others cost
/// the same.
pub const SHM_FORMATS: [wl_shm::Format; 4] =
    [wl_shm::Format::Xrgb8888, wl_shm::Format::Argb8888, wl_shm::Format::Xbgr8888, wl_shm::Format::Abgr8888];

/// The same as DRM fourccs, for dmabufs.
pub const DMABUF_FORMATS: [Fourcc; 4] = [Fourcc::Xrgb8888, Fourcc::Argb8888, Fourcc::Xbgr8888, Fourcc::Abgr8888];

/// Byte order of a 32-bit pixel in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// B, G, R, A: XRGB8888 and ARGB8888 (little-endian words).
    Bgra,
    /// R, G, B, A: XBGR8888 and ABGR8888, and PNG.
    Rgba,
}

impl Order {
    pub fn of_shm(format: wl_shm::Format) -> Option<Order> {
        match format {
            wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888 => Some(Order::Bgra),
            wl_shm::Format::Xbgr8888 | wl_shm::Format::Abgr8888 => Some(Order::Rgba),
            _ => None,
        }
    }

    /// What the GPU is asked to read back in, so that rows go to the
    /// client as they are.
    pub fn fourcc(self) -> Fourcc {
        match self {
            Order::Bgra => Fourcc::Argb8888,
            Order::Rgba => Fourcc::Abgr8888,
        }
    }
}

/// Copy `h` rows of `w` pixels from tightly packed `src` in `from` order
/// into `dst`, whose rows start `stride` bytes apart, in `to` order.
pub fn copy_rows(src: &[u8], from: Order, dst: &mut [u8], stride: usize, to: Order, (w, h): (usize, usize)) {
    let row = w * 4;
    assert!(stride >= row && src.len() >= row * h && dst.len() >= stride * h.saturating_sub(1) + row, "rows out of bounds");
    if from == to && stride == row {
        dst[..row * h].copy_from_slice(&src[..row * h]);
        return;
    }
    for (s, d) in src.chunks_exact(row).zip(dst.chunks_mut(stride)).take(h) {
        let d = &mut d[..row];
        if from == to {
            d.copy_from_slice(s);
        } else {
            // Red and blue trade places; green and alpha stay.
            for (s, d) in s.as_chunks::<4>().0.iter().zip(d.as_chunks_mut::<4>().0) {
                *d = [s[2], s[1], s[0], s[3]];
            }
        }
    }
}

/// The physical pixels a logical region covers on an output of physical
/// `size` at `scale`, clipped to the output; `None` when nothing is left.
/// Edges round to the nearest pixel, so regions that touch in logical
/// pixels touch in physical ones too.
pub fn physical_region((x, y, w, h): (f64, f64, f64, f64), scale: f64, size: Size<i32, Physical>) -> Option<Rectangle<i32, Physical>> {
    if ![x, y, w, h, scale].iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let edge = |v: f64, max: i32| (v * scale).round().clamp(0.0, max as f64) as i32;
    let (x0, y0) = (edge(x, size.w), edge(y, size.h));
    let (x1, y1) = (edge(x + w, size.w), edge(y + h, size.h));
    (x1 > x0 && y1 > y0).then(|| Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into()))
}

/// A presentation time as the protocols send it: seconds split into high
/// and low 32 bits, and nanoseconds.
pub fn time_parts(t: std::time::Duration) -> (u32, u32, u32) {
    let secs = t.as_secs();
    ((secs >> 32) as u32, secs as u32, t.subsec_nanos())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_land_at_the_clients_stride_in_its_byte_order() {
        // Two rows of two pixels, RGBA as read back.
        let src = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let mut dst = [0u8; 2 * 12];
        copy_rows(&src, Order::Rgba, &mut dst, 12, Order::Bgra, (2, 2));
        assert_eq!(&dst[..8], &[3, 2, 1, 4, 7, 6, 5, 8]);
        assert_eq!(&dst[8..12], &[0; 4], "padding at the end of a row is left alone");
        assert_eq!(&dst[12..20], &[11, 10, 9, 12, 15, 14, 13, 16]);
        let mut same = [0u8; 16];
        copy_rows(&src, Order::Bgra, &mut same, 8, Order::Bgra, (2, 2));
        assert_eq!(same, src);
        // The last row may end at the buffer's end, without its padding.
        let mut tight = [0u8; 12 + 8];
        copy_rows(&src, Order::Rgba, &mut tight, 12, Order::Rgba, (2, 2));
        assert_eq!(&tight[12..], &src[8..]);
    }

    #[test]
    fn formats_pair_with_their_byte_order() {
        // The read-back of either byte order is that order's alpha format.
        for shm in SHM_FORMATS {
            let order = Order::of_shm(shm).unwrap();
            assert!(matches!((order, order.fourcc()), (Order::Bgra, Fourcc::Argb8888) | (Order::Rgba, Fourcc::Abgr8888)));
        }
        assert_eq!(Order::of_shm(wl_shm::Format::Xrgb8888), Some(Order::Bgra));
        assert_eq!(Order::of_shm(wl_shm::Format::Rgb565), None);
    }

    #[test]
    fn logical_regions_cover_whole_physical_pixels_on_the_output() {
        let size = Size::from((3840, 2160));
        assert_eq!(physical_region((10.0, 20.0, 100.0, 50.0), 2.0, size), Some(Rectangle::new((20, 40).into(), (200, 100).into())));
        // At 1.5× edges round, so neighbours share an edge.
        let a = physical_region((0.0, 0.0, 101.0, 10.0), 1.5, size).unwrap();
        let b = physical_region((101.0, 0.0, 101.0, 10.0), 1.5, size).unwrap();
        assert_eq!(a.loc.x + a.size.w, b.loc.x);
        // Clipped to the output; nothing left is no region.
        assert_eq!(physical_region((1900.0, 1000.0, 500.0, 500.0), 2.0, size), Some(Rectangle::new((3800, 2000).into(), (40, 160).into())));
        assert_eq!(physical_region((-50.0, -50.0, 60.0, 60.0), 1.0, size), Some(Rectangle::new((0, 0).into(), (10, 10).into())));
        assert_eq!(physical_region((5000.0, 0.0, 10.0, 10.0), 1.0, size), None);
        assert_eq!(physical_region((0.0, 0.0, 0.0, 10.0), 1.0, size), None);
        assert_eq!(physical_region((0.0, f64::NAN, 10.0, 10.0), 1.0, size), None);
    }

    #[test]
    fn times_split_as_the_protocols_want() {
        let t = std::time::Duration::new((7 << 32) + 5, 999);
        assert_eq!(time_parts(t), (7, 5, 999));
    }
}
