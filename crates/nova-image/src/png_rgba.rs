// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A PNG from any reader (a file, bytes) as straight RGBA, whatever colours
//! it was stored in: palette, 16 bits, grey and their alpha made 8-bit RGBA.
//! Why it was not read stays in the caller's words ([`PngError`]).

use std::io::Read;

/// Why a PNG was not read.
#[derive(Debug, Clone, PartialEq)]
pub enum PngError {
    /// Its library could not read it: the library's words, in English.
    Broken(String),
    /// Its header claims more pixels than the caller's limit (`w`×`h`).
    TooBig(u32, u32),
    /// A palette left unexpanded (the reader expands palettes: not seen).
    Palette,
}

impl std::fmt::Display for PngError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PngError::Broken(words) => f.write_str(words),
            PngError::TooBig(w, h) => write!(f, "{w}×{h}: {}", crate::TOO_BIG),
            PngError::Palette => f.write_str("palette PNGs are not expanded"),
        }
    }
}

/// The PNG read from `src` as straight RGBA: its width, height and pixels.
/// One of more than `max_pixels` is refused before its pixels are read.
pub fn read_png<R: Read>(src: R, max_pixels: u64) -> Result<(u32, u32, Vec<u8>), PngError> {
    let broken = |e: png::DecodingError| PngError::Broken(e.to_string());
    let mut decoder = png::Decoder::new(src);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(broken)?;
    let (w, h) = (reader.info().width, reader.info().height);
    if w as u64 * h as u64 > max_pixels {
        return Err(PngError::TooBig(w, h));
    }
    let mut buf = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).map_err(broken)?;
    let px = &buf[..frame.buffer_size()];
    let rgba = match frame.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err(PngError::Palette),
    };
    Ok((frame.width, frame.height, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1×1 PNG of `px`; Indexed gets a palette of one colour.
    fn png_of(color: png::ColorType, depth: png::BitDepth, px: &[u8], trns: Option<&[u8]>) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 1, 1);
        enc.set_color(color);
        enc.set_depth(depth);
        if color == png::ColorType::Indexed {
            enc.set_palette(vec![200, 100, 50]);
        }
        if let Some(t) = trns {
            enc.set_trns(t.to_vec());
        }
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(px).unwrap();
        drop(writer);
        out
    }

    /// A palette (with and without transparency) and 16 bits come out as straight 8-bit RGBA.
    #[test]
    fn a_palette_and_sixteen_bits_come_out_straight_rgba() {
        use png::{BitDepth::*, ColorType::*};
        let read = |png: Vec<u8>| read_png(png.as_slice(), 1).unwrap().2;
        assert_eq!(read(png_of(Indexed, Eight, &[0], None)), [200, 100, 50, 255]);
        assert_eq!(read(png_of(Indexed, Eight, &[0], Some(&[128]))), [200, 100, 50, 128]);
        assert_eq!(read(png_of(Rgba, Sixteen, &[200, 1, 100, 2, 50, 3, 128, 4], None)), [200, 100, 50, 128]);
        assert_eq!(read(png_of(Grayscale, Sixteen, &[9, 1], None)), [9, 9, 9, 255]);
    }

    /// A broken file says the library's words; a picture over the limit says its size.
    #[test]
    fn a_broken_or_too_big_png_says_why() {
        let png = png_of(png::ColorType::Rgb, png::BitDepth::Eight, &[1, 2, 3], None);
        assert_eq!(read_png(&png[..30], 1), Err(PngError::Broken("unexpected end of file".into())));
        assert_eq!(read_png(png.as_slice(), 0), Err(PngError::TooBig(1, 1)));
        assert_eq!(PngError::TooBig(1, 1).to_string(), "1×1: слишком большая картинка");
        assert!(read_png(&b"not a png"[..], 1).is_err());
    }
}
