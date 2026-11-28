// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A photo turned upright: cameras write the pixels as the sensor saw
//! them and put which way is up in EXIF's Orientation tag (0x0112, values
//! 1–8 of the EXIF 2.3 standard, the table libjpeg-turbo's `jpegtran` and
//! Pillow's `ImageOps.exif_transpose` follow). The tag is read by
//! `kamadak-exif`.

/// The Orientation of an EXIF block as a JPEG's APP1 holds it (the TIFF
/// header on, without `Exif\0\0`); 1 (as it is) when it says nothing.
pub(crate) fn exif_orientation(raw: &[u8]) -> u8 {
    let Ok(exif) = exif::Reader::new().read_raw(raw.to_vec()) else { return 1 };
    exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .filter(|v| (1..=8).contains(v))
        .map_or(1, |v| v as u8)
}

/// `rgba` (`w`×`h`) turned as EXIF Orientation `o` says: its new width,
/// height and pixels. 1 and anything unknown leave it as it is.
pub fn orient(w: u32, h: u32, rgba: Vec<u8>, o: u8) -> (u32, u32, Vec<u8>) {
    if !(2..=8).contains(&o) || rgba.len() != w as usize * h as usize * 4 {
        return (w, h, rgba);
    }
    // 5–8 turn a quarter: width and height trade places.
    let (dw, dh) = if o >= 5 { (h, w) } else { (w, h) };
    let (wm, hm) = (w - 1, h - 1);
    let mut out = vec![0u8; rgba.len()];
    for y in 0..dh {
        for x in 0..dw {
            // Which pixel of the stored picture lands at (x, y).
            let (sx, sy) = match o {
                2 => (wm - x, y),
                3 => (wm - x, hm - y),
                4 => (x, hm - y),
                5 => (y, x),
                6 => (y, hm - x),
                7 => (wm - y, hm - x),
                _ => (wm - y, x),
            };
            let (s, d) = (((sy * w + sx) * 4) as usize, ((y * dw + x) * 4) as usize);
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    (dw, dh, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3×2 picture whose pixels are numbered 0…5 row by row:
    ///   0 1 2
    ///   3 4 5
    fn numbered() -> Vec<u8> {
        (0..6u8).flat_map(|i| [i, 0, 0, 255]).collect()
    }

    fn turned(o: u8) -> (u32, u32, Vec<u8>) {
        let (w, h, px) = orient(3, 2, numbered(), o);
        (w, h, px.chunks(4).map(|p| p[0]).collect())
    }

    #[test]
    fn each_orientation_lands_as_the_exif_table_says() {
        assert_eq!(turned(1), (3, 2, vec![0, 1, 2, 3, 4, 5]));
        assert_eq!(turned(2), (3, 2, vec![2, 1, 0, 5, 4, 3]), "mirrored");
        assert_eq!(turned(3), (3, 2, vec![5, 4, 3, 2, 1, 0]), "upside down");
        assert_eq!(turned(4), (3, 2, vec![3, 4, 5, 0, 1, 2]), "flipped");
        assert_eq!(turned(5), (2, 3, vec![0, 3, 1, 4, 2, 5]), "transposed");
        // A phone held upright: the sensor's left column is the top row.
        assert_eq!(turned(6), (2, 3, vec![3, 0, 4, 1, 5, 2]), "a quarter clockwise");
        assert_eq!(turned(7), (2, 3, vec![5, 2, 4, 1, 3, 0]), "transversed");
        assert_eq!(turned(8), (2, 3, vec![2, 5, 1, 4, 0, 3]), "a quarter counter-clockwise");
        assert_eq!(turned(9), (3, 2, vec![0, 1, 2, 3, 4, 5]), "unknown: as it is");
    }

    #[test]
    fn the_tag_is_read_from_a_tiff_block() {
        // Little-endian TIFF, one IFD with one entry: Orientation = 6.
        let mut raw = b"II*\0\x08\0\0\0".to_vec();
        raw.extend([1, 0]);
        raw.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        raw.extend([0, 0, 0, 0]);
        assert_eq!(exif_orientation(&raw), 6);
        assert_eq!(exif_orientation(b"not exif"), 1);
    }
}
