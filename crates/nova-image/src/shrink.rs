// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A picture made smaller to keep: fitted into a square of a side, as a
//! PNG. For pictures kept on disk (a chat's shots), not for drawing.

/// The picture in `bytes` (any kind [`crate::decode`] reads) as a PNG at
/// most `side` px on its longer side; `None` when it already fits, is not
/// opaque (fitting premultiplies its pixels, and a PNG is straight) or
/// does not decode within `max_pixels`.
pub fn shrink_png(bytes: &[u8], side: u32, max_pixels: u64) -> Option<Vec<u8>> {
    let (w, h, mut rgba) = crate::decode(bytes, max_pixels).ok()?;
    if w.max(h) <= side || rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
        return None;
    }
    let k = side as f64 / w.max(h) as f64;
    let (tw, th) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
    crate::premultiply(&mut rgba);
    let region = crate::Region { x: 0.0, y: 0.0, w: w as f64, h: h as f64 };
    encode_png(tw, th, &crate::resample(&rgba, w, h, region, tw, th)).ok()
}

/// RGBA rows `w`×`h` as a PNG file's bytes.
pub fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    encode_png_text(w, h, rgba, &[])
}

/// As [`encode_png`], with `text` as its tEXt chunks (keyword, Latin-1
/// value), ahead of the pixels: what freedesktop's thumbnails carry.
pub fn encode_png_text(w: u32, h: u32, rgba: &[u8], text: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    for (key, value) in text {
        enc.add_text_chunk((*key).to_string(), (*value).to_string()).map_err(|e| e.to_string())?;
    }
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// The tEXt and iTXt chunks of the PNG in `bytes` that come ahead of its
/// pixels, as (keyword, value); none when it is no PNG.
pub fn png_text(bytes: &[u8]) -> Vec<(String, String)> {
    let Ok(reader) = png::Decoder::new(std::io::Cursor::new(bytes)).read_info() else { return Vec::new() };
    let info = reader.info();
    let latin = info.uncompressed_latin1_text.iter().map(|t| (t.keyword.clone(), t.text.clone()));
    let utf8 = info.utf8_text.iter().filter_map(|t| Some((t.keyword.clone(), t.get_text().ok()?)));
    latin.chain(utf8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_chunks_go_in_and_come_back() {
        let png = encode_png_text(2, 1, &[1, 2, 3, 255, 4, 5, 6, 255], &[("Thumb::MTime", "1700000000"), ("Thumb::URI", "file:///a%20b.jpg")]).unwrap();
        let text = png_text(&png);
        assert!(text.contains(&("Thumb::MTime".into(), "1700000000".into())));
        assert!(text.contains(&("Thumb::URI".into(), "file:///a%20b.jpg".into())));
        assert_eq!(crate::decode(&png, 16).unwrap().2, [1, 2, 3, 255, 4, 5, 6, 255]);
        assert!(png_text(b"not a png").is_empty());
    }

    #[test]
    fn a_big_opaque_picture_is_fitted_and_others_left_as_they_are() {
        let big = encode_png(400, 100, &[10, 20, 30, 255].repeat(400 * 100)).unwrap();
        let small = shrink_png(&big, 200, 1 << 20).expect("shrunk");
        let (w, h, px) = crate::decode(&small, 1 << 20).unwrap();
        assert_eq!((w, h, &px[..4]), (200, 50, &[10, 20, 30, 255][..]));
        assert_eq!(shrink_png(&small, 200, 1 << 20), None, "fits already");
        let clear = encode_png(400, 100, &[10, 20, 30, 0].repeat(400 * 100)).unwrap();
        assert_eq!(shrink_png(&clear, 200, 1 << 20), None, "not opaque");
        assert_eq!(shrink_png(b"text", 200, 1 << 20), None);
    }
}
