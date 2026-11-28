// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A recorded frame's pixels, on the writer's thread: the size it is
//! written at, the part that changed in those pixels, and that part
//! scaled down by averaging — the same pixels a scaled whole frame has
//! there, so changed parts drawn over a key frame match it exactly.

/// One side of a frame `w`×`h` whose longer side is brought down to `max`
/// (as screenshots are, `nova_screenshot::pixels::shrink`); a smaller frame stays as it is.
pub fn fit((w, h): (u32, u32), max: u32) -> (u32, u32) {
    let long = w.max(h);
    if max == 0 || long <= max {
        return (w, h);
    }
    let side = |v: u32| ((v as u64 * max as u64 / long as u64) as u32).max(1);
    (side(w), side(h))
}

/// The source pixels target pixel `i` of `n` averages, on a side of `len`.
fn span(i: u32, n: u32, len: u32) -> (u32, u32) {
    let a = (i as u64 * len as u64 / n as u64) as u32;
    (a, ((((i + 1) as u64 * len as u64) / n as u64) as u32).max(a + 1))
}

/// The box of target pixels (`x, y, w, h` of a `dst` picture) that holds
/// everything `damage` (rectangles `x, y, w, h` in the `src` frame)
/// touched; `None` when nothing in the frame changed.
pub fn changed_box(damage: &[(i32, i32, i32, i32)], src: (u32, u32), dst: (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for &(x, y, w, h) in damage.iter().filter(|d| d.2 > 0 && d.3 > 0) {
        x0 = x0.min(x as i64);
        y0 = y0.min(y as i64);
        x1 = x1.max(x as i64 + w as i64);
        y1 = y1.max(y as i64 + h as i64);
    }
    let (x0, y0) = (x0.max(0), y0.max(0));
    let (x1, y1) = (x1.min(src.0 as i64), y1.min(src.1 as i64));
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    // A target pixel per source edge, one more each side: the spans of
    // the average never leave a touched pixel out.
    let to = |v: i64, s: u32, d: u32| v * d as i64 / s as i64;
    let tx0 = (to(x0, src.0, dst.0) - 1).max(0) as u32;
    let ty0 = (to(y0, src.1, dst.1) - 1).max(0) as u32;
    let tx1 = ((to(x1, src.0, dst.0) + 2).min(dst.0 as i64)) as u32;
    let ty1 = ((to(y1, src.1, dst.1) + 2).min(dst.1 as i64)) as u32;
    Some((tx0, ty0, tx1 - tx0, ty1 - ty0))
}

/// The part `(x, y, w, h)` of `rgba` (`src`, tightly packed) scaled to a
/// `dst` picture, as RGB rows: each pixel the average of those it covers.
pub fn scaled_rgb(rgba: &[u8], src: (u32, u32), dst: (u32, u32), (x, y, w, h): (u32, u32, u32, u32)) -> Vec<u8> {
    let (sw, sh) = src;
    let (dw, dh) = (dst.0.clamp(1, sw.max(1)), dst.1.clamp(1, sh.max(1)));
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for ty in y..(y + h).min(dh) {
        let (y0, y1) = span(ty, dh, sh);
        for tx in x..(x + w).min(dw) {
            let (x0, x1) = span(tx, dw, sw);
            let mut sum = [0u32; 3];
            for sy in y0..y1 {
                let row = &rgba[(sy * sw * 4) as usize..][..(sw * 4) as usize];
                for px in row[(x0 * 4) as usize..(x1 * 4) as usize].as_chunks::<4>().0 {
                    sum[0] += px[0] as u32;
                    sum[1] += px[1] as u32;
                    sum[2] += px[2] as u32;
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    out
}

/// What share of a `size` frame the box `(x, y, w, h)` covers.
pub fn share((_, _, w, h): (u32, u32, u32, u32), size: (u32, u32)) -> f64 {
    (w as f64 * h as f64) / (size.0.max(1) as f64 * size.1.max(1) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame whose every pixel differs from its neighbours.
    fn noise(w: u32, h: u32) -> Vec<u8> {
        (0..w * h).flat_map(|i| [(i * 7 % 251) as u8, (i * 13 % 241) as u8, (i * 31 % 239) as u8, 255]).collect()
    }

    #[test]
    fn frames_fit_the_longest_side() {
        assert_eq!(fit((3840, 2160), 1280), (1280, 720));
        assert_eq!(fit((1080, 1920), 1280), (720, 1280));
        assert_eq!(fit((800, 600), 1280), (800, 600), "smaller ones stay");
        assert_eq!(fit((800, 600), 0), (800, 600));
    }

    #[test]
    fn scaled_frames_average_as_screenshots_do() {
        let (w, h) = (37, 23);
        let rgba = noise(w, h);
        let dst = fit((w, h), 16);
        let (_, _, reference) = nova_screenshot::pixels::shrink(w, h, &rgba, dst.0, dst.1);
        let rgb: Vec<u8> = reference.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        assert_eq!(scaled_rgb(&rgba, (w, h), dst, (0, 0, dst.0, dst.1)), rgb);
        // Unscaled: the pixels themselves.
        let same = scaled_rgb(&rgba, (w, h), (w, h), (2, 3, 4, 5));
        assert_eq!(&same[..3], &rgba[((3 * w + 2) * 4) as usize..][..3]);
    }

    #[test]
    fn a_changed_part_is_the_scaled_frame_there() {
        let (w, h) = (101, 67);
        let rgba = noise(w, h);
        let dst = fit((w, h), 40);
        let whole = scaled_rgb(&rgba, (w, h), dst, (0, 0, dst.0, dst.1));
        let b = changed_box(&[(30, 20, 9, 5), (60, 40, 3, 3)], (w, h), dst).unwrap();
        let part = scaled_rgb(&rgba, (w, h), dst, b);
        for row in 0..b.3 {
            let at = (((b.1 + row) * dst.0 + b.0) * 3) as usize;
            assert_eq!(&part[(row * b.2 * 3) as usize..][..(b.2 * 3) as usize], &whole[at..at + (b.2 * 3) as usize]);
        }
        // Every touched source pixel lands inside the box.
        let (x0, y0) = (30 * dst.0 / w, 20 * dst.1 / h);
        let (x1, y1) = (63 * dst.0 / w, 43 * dst.1 / h);
        assert!(b.0 <= x0 && b.1 <= y0 && b.0 + b.2 > x1 && b.1 + b.3 > y1, "{b:?}");
    }

    #[test]
    fn nothing_changed_is_no_box() {
        assert_eq!(changed_box(&[], (100, 100), (50, 50)), None);
        assert_eq!(changed_box(&[(200, 200, 5, 5)], (100, 100), (50, 50)), None, "off the frame");
        assert_eq!(changed_box(&[(0, 0, 100, 100)], (100, 100), (50, 50)), Some((0, 0, 50, 50)));
        assert!((share((0, 0, 50, 25), (100, 100)) - 0.125).abs() < 1e-9);
    }
}
