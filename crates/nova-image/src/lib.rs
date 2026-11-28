// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A picture file as straight RGBA: PNG, JPEG, WebP, GIF (its first
//! frame) or SVG, told by its first bytes, not by a name. A photo is
//! turned upright as its EXIF says ([`fn@orient`]). A picture of more than
//! the caller's limit of pixels is refused before it is decoded: a small
//! file can claim a huge picture. Blocks: decode off the main thread.
//! [`resample`] makes a part of a picture any size, as Pillow and
//! ImageMagick do (Lanczos); [`shrink_png`] fits a picture to keep into a
//! side, as a PNG; [`read_png`] reads a PNG from any reader, its
//! errors left to the caller's words; [`encode_png_text`] and [`png_text`] write and read a
//! PNG's text chunks (a thumbnail's source and its time).

mod orient;
mod png_rgba;
mod scale;
mod shrink;
mod svg;

pub use orient::orient;
pub use png_rgba::{read_png, PngError};
pub use scale::{premultiply, resample, Region};
pub use shrink::{encode_png, encode_png_text, png_text, shrink_png};
use std::io::Cursor;

/// The kinds of picture [`decode`] reads, by their first bytes.
pub fn kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if svg::is_svg(bytes) {
        Some("image/svg+xml")
    } else {
        None
    }
}

/// Straight RGBA of the picture in `bytes`: its width, height and pixels.
pub fn decode(bytes: &[u8], max_pixels: u64) -> Result<(u32, u32, Vec<u8>), String> {
    match kind(bytes) {
        Some("image/png") => png(bytes, max_pixels),
        Some("image/jpeg") => jpeg(bytes, max_pixels),
        Some("image/webp") => webp(bytes, max_pixels),
        Some("image/gif") => gif(bytes, max_pixels),
        Some("image/svg+xml") => svg::render(bytes, max_pixels),
        _ => Err("не картинка".into()),
    }
}

/// A picture its library could not read, in words for the user: the
/// libraries say it in English (#965), and what the user can do is the
/// same whatever they say. The library's words go to the caller's log.
pub(crate) fn broken(kind: &str, e: impl std::fmt::Debug) -> String {
    tracing::debug!(kind, err = ?e, "image: cannot decode");
    format!("файл {kind} повреждён или обрезан")
}

/// A picture too big to make room for.
const TOO_BIG: &str = "слишком большая картинка";

pub(crate) fn check(w: u32, h: u32, max_pixels: u64) -> Result<(), String> {
    if w == 0 || h == 0 || w as u64 * h as u64 > max_pixels {
        return Err(format!("{w}×{h}: {TOO_BIG}"));
    }
    Ok(())
}

fn png(bytes: &[u8], max_pixels: u64) -> Result<(u32, u32, Vec<u8>), String> {
    read_png(Cursor::new(bytes), max_pixels).map_err(|e| match e {
        PngError::Broken(words) => broken("PNG", words),
        PngError::TooBig(..) => e.to_string(),
        PngError::Palette => "палитра не развёрнута".into(),
    })
}

fn jpeg(bytes: &[u8], max_pixels: u64) -> Result<(u32, u32, Vec<u8>), String> {
    use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(Cursor::new(bytes), options);
    decoder.decode_headers().map_err(|e| broken("JPEG", e))?;
    let info = decoder.info().ok_or_else(|| broken("JPEG", "no header"))?;
    let (w, h) = (info.width as u32, info.height as u32);
    check(w, h, max_pixels)?;
    if decoder.output_colorspace() != Some(ColorSpace::RGBA) {
        return Err(broken("JPEG", "not in RGBA"));
    }
    let rgba = decoder.decode().map_err(|e| broken("JPEG", e))?;
    // A phone writes the picture as its sensor saw it and says in EXIF
    // which way is up.
    let turn = decoder.exif().map_or(1, |raw| orient::exif_orientation(raw));
    Ok(orient(w, h, rgba, turn))
}

fn webp(bytes: &[u8], max_pixels: u64) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|e| broken("WebP", e))?;
    let (w, h) = decoder.dimensions();
    check(w, h, max_pixels)?;
    let mut buf = vec![0; decoder.output_buffer_size().ok_or(TOO_BIG)?];
    decoder.read_image(&mut buf).map_err(|e| broken("WebP", e))?;
    let rgba = if decoder.has_alpha() { buf } else { buf.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect() };
    Ok((w, h, rgba))
}

fn gif(bytes: &[u8], max_pixels: u64) -> Result<(u32, u32, Vec<u8>), String> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options.read_info(Cursor::new(bytes)).map_err(|e| broken("GIF", e))?;
    let (w, h) = (decoder.width() as u32, decoder.height() as u32);
    check(w, h, max_pixels)?;
    let frame = decoder.read_next_frame().map_err(|e| broken("GIF", e))?.ok_or("в GIF нет кадров")?;
    // The first frame on the canvas it may be smaller than.
    let mut canvas = vec![0u8; w as usize * h as usize * 4];
    let (fw, fh) = (frame.width as usize, frame.height as usize);
    for y in 0..fh {
        let cy = y + frame.top as usize;
        if cy >= h as usize {
            break;
        }
        for x in 0..fw {
            let cx = x + frame.left as usize;
            if cx >= w as usize {
                break;
            }
            let (s, d) = ((y * fw + x) * 4, (cy * w as usize + cx) * 4);
            canvas[d..d + 4].copy_from_slice(&frame.buffer[s..s + 4]);
        }
    }
    Ok((w, h, canvas))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG of `w`×`h` of colour type `color` (pixels all `px`).
    fn png_of(w: u32, h: u32, color: png::ColorType, px: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(color);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let data: Vec<u8> = (0..w * h).flat_map(|_| px.iter().copied()).collect();
        writer.write_image_data(&data).unwrap();
        drop(writer);
        out
    }

    #[test]
    fn pngs_of_every_colour_type_come_out_rgba() {
        assert_eq!(decode(&png_of(2, 1, png::ColorType::Rgba, &[1, 2, 3, 4]), 100).unwrap(), (2, 1, vec![1, 2, 3, 4, 1, 2, 3, 4]));
        assert_eq!(decode(&png_of(1, 1, png::ColorType::Rgb, &[1, 2, 3]), 100).unwrap().2, [1, 2, 3, 255]);
        assert_eq!(decode(&png_of(1, 1, png::ColorType::Grayscale, &[9]), 100).unwrap().2, [9, 9, 9, 255]);
        assert_eq!(decode(&png_of(1, 1, png::ColorType::GrayscaleAlpha, &[9, 7]), 100).unwrap().2, [9, 9, 9, 7]);
    }

    #[test]
    fn too_many_pixels_or_no_picture_is_refused() {
        assert!(decode(&png_of(20, 20, png::ColorType::Rgb, &[0, 0, 0]), 399).unwrap_err().contains("20×20"));
        assert_eq!(decode(b"hello", 100), Err("не картинка".into()));
        // #965: a cut-off file is said in Russian, not as its library says it.
        let png = png_of(20, 20, png::ColorType::Rgb, &[7, 8, 9]);
        assert_eq!(decode(&png[..png.len() - 20], 1000), Err("файл PNG повреждён или обрезан".into()));
        assert_eq!(decode(&png[..30], 1000), Err("файл PNG повреждён или обрезан".into()));
        for head in [&b"GIF89a\x01"[..], &b"RIFF\0\0\0\0WEBPVP8 "[..], &[0xFF, 0xD8, 0xFF, 0xE0, 0, 16][..], &b"<svg><g"[..]] {
            let e = decode(head, 1000).unwrap_err();
            assert!(e.contains("повреждён"), "{e}");
        }
        assert_eq!(kind(b"GIF89a..."), Some("image/gif"));
        assert_eq!(kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
    }
}
