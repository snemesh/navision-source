// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the slices of a baked shadow go, along one axis, in whole
//! physical pixels: the edges are rounded once and neighbouring slices
//! share them, so at any scale the slices tile without gaps or overlaps
//! and the corners are copied 1:1 from the texture.

/// One slice along an axis: texels of the baked texture and the physical
/// pixels they are drawn to, as (start, length).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub src: (i32, i32),
    pub dst: (i32, i32),
}

/// The slices of one axis of a shadow baked into `texels` px.
///
/// `origin` is where the texture's first texel belongs (logical). Sliced,
/// the texture holds two corners of `corner` logical px around a middle
/// row of one logical px, which is stretched by `grow` logical px (the
/// shape is that much longer than the baked one); the far corner keeps
/// its own texels, drawn `grow` further on.
pub(super) fn axis(sliced: bool, scale: f64, origin: f32, texels: i32, corner: f32, grow: f32) -> Vec<Span> {
    let at = |v: f32| (v as f64 * scale).round() as i32;
    let near = at(origin);
    if !sliced {
        return vec![Span { src: (0, texels), dst: (near, texels) }];
    }
    let far = at(origin + grow);
    let (s1, s2) = (at(corner), at(corner + 1.0));
    // Destination edges, each shared by the slices on both sides of it.
    let (d1, d2, d3) = (near + s1, (far + s2).max(near + s1), far + texels);
    vec![
        Span { src: (0, s1), dst: (near, d1 - near) },
        Span { src: (s1, s2 - s1), dst: (d1, d2 - d1) },
        Span { src: (s2, texels - s2), dst: (d2, d3 - d2) },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shadow's two axes as the painter lays them out: a 40 px texture
    /// (16 px corners, margin 8) for a shape `len` long at `x`.
    fn spans(scale: f64, x: f32, len: f32) -> Vec<Span> {
        let (margin, baked) = (8.0f32, 24.0f32);
        let texels = ((baked + 2.0 * margin) * scale as f32).ceil() as i32;
        axis(true, scale, x - margin, texels, margin + baked / 2.0, len - baked)
    }

    fn assert_tiles(s: &[Span]) {
        for pair in s.windows(2) {
            assert_eq!(pair[0].dst.0 + pair[0].dst.1, pair[1].dst.0, "no gap, no overlap: {s:?}");
            assert_eq!(pair[0].src.0 + pair[0].src.1, pair[1].src.0, "{s:?}");
        }
        assert!(s.iter().all(|p| p.dst.1 > 0 && p.src.1 > 0), "{s:?}");
    }

    #[test]
    fn the_nine_slices_cover_the_frame_exactly_at_fractional_scales() {
        for scale in [1.25, 1.5, 1.75] {
            for (x, y, w, h) in [(10.0, 20.0, 300.0, 200.0), (33.3, 7.7, 101.0, 77.0), (0.5, 0.25, 64.0, 129.0)] {
                let (cols, rows) = (spans(scale, x, w), spans(scale, y, h));
                assert_tiles(&cols);
                assert_tiles(&rows);
                // The nine rects cover the frame's bounds once each pixel.
                let (x0, x1) = (cols[0].dst.0, cols[2].dst.0 + cols[2].dst.1);
                let (y0, y1) = (rows[0].dst.0, rows[2].dst.0 + rows[2].dst.1);
                let mut seen = vec![0u8; ((x1 - x0) * (y1 - y0)) as usize];
                for r in &rows {
                    for c in &cols {
                        for yy in r.dst.0..r.dst.0 + r.dst.1 {
                            for xx in c.dst.0..c.dst.0 + c.dst.1 {
                                seen[((yy - y0) * (x1 - x0) + xx - x0) as usize] += 1;
                            }
                        }
                    }
                }
                assert!(seen.iter().all(|&n| n == 1), "scale {scale}, frame {x},{y} {w}x{h}");
                // Corners are copied 1:1.
                for s in [cols[0], cols[2], rows[0], rows[2]] {
                    assert_eq!(s.src.1, s.dst.1, "scale {scale}: {s:?}");
                }
                // The far edge lands where the shape ends, within a pixel.
                let end = ((x + w + 8.0) as f64 * scale) as i32;
                assert!((x1 - end).abs() <= 2, "{x1} vs {end}");
            }
        }
    }

    #[test]
    fn whole_scales_tile_as_before() {
        for scale in [1.0, 2.0] {
            let cols = spans(scale, 10.0, 300.0);
            assert_tiles(&cols);
            let s = scale as i32;
            assert_eq!(cols[0].dst, (2 * s, 20 * s));
            assert_eq!(cols[1].dst, (22 * s, 277 * s));
            assert_eq!(cols[2].dst, (299 * s, 19 * s));
        }
    }

    #[test]
    fn an_unsliced_axis_is_the_texture_one_to_one() {
        let s = axis(false, 1.5, 10.3, 61, 0.0, 0.0);
        assert_eq!(s, vec![Span { src: (0, 61), dst: (15, 61) }]);
    }
}
