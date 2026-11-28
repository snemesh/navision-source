// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The picture as an engine reads it best, twice: in colour, and grey by
//! brightness (light words on coloured plates are lost when the engine
//! makes grey of colour its own way, and dark words on a dimmed screen
//! when it is given grey) — both on white where it is transparent, and
//! twice as large when it is a small screen's: interface text of a dozen
//! pixels is read far more surely at two dozen.

/// A picture whose longer side is under this is read twice as large.
const SMALL: u32 = 2400;

/// The picture to read, as two PNGs.
pub struct Prepared {
    pub colour: Vec<u8>,
    pub grey: Vec<u8>,
    /// How many times larger than the picture they are.
    pub k: f32,
}

/// `rgba` (`size`) as the PNGs to read.
pub fn prepare(rgba: &[u8], size: (u32, u32)) -> Result<Prepared, String> {
    let (w, h) = size;
    if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
        return Err("the picture is empty".into());
    }
    // Over white, as a page is; premultiplied or straight, an opaque pixel
    // is the same, a clear one is white.
    let rgb: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let a = p[3] as f32 / 255.0;
            let over = |c: u8| if p[3] == 255 { c } else { (c as f32 * a + 255.0 * (1.0 - a)).round().clamp(0.0, 255.0) as u8 };
            [over(p[0]), over(p[1]), over(p[2])]
        })
        .collect();
    let grey: Vec<u8> = rgb.as_chunks::<3>().0.iter().map(|p| (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32).round() as u8).collect();
    let k = if w.max(h) < SMALL { 2 } else { 1 };
    let (ow, oh) = (w * k, h * k);
    let (rgb, grey) = if k == 1 { (rgb, grey) } else { (double(&rgb, w, h, 3), double(&grey, w, h, 1)) };
    Ok(Prepared { colour: encode(&rgb, (ow, oh), png::ColorType::Rgb)?, grey: encode(&grey, (ow, oh), png::ColorType::Grayscale)?, k: k as f32 })
}

fn encode(px: &[u8], (w, h): (u32, u32), color: png::ColorType) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(color);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(px).map_err(|e| e.to_string())?;
    drop(writer);
    Ok(out)
}

/// Rows of `n` channels twice as large each way, each new pixel between
/// its old neighbours (bilinear): letters keep their shape, not their steps.
fn double(px: &[u8], w: u32, h: u32, n: usize) -> Vec<u8> {
    let (ow, oh) = (w * 2, h * 2);
    let mut out = vec![0u8; (ow * oh) as usize * n];
    let at = |x: u32, y: u32, c: usize| px[(y * w + x) as usize * n + c] as f32;
    for oy in 0..oh {
        let sy = ((oy as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, (h - 1) as f32);
        let (y0, fy) = (sy.floor() as u32, sy.fract());
        let y1 = (y0 + 1).min(h - 1);
        for ox in 0..ow {
            let sx = ((ox as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, (w - 1) as f32);
            let (x0, fx) = (sx.floor() as u32, sx.fract());
            let x1 = (x0 + 1).min(w - 1);
            let o = (oy * ow + ox) as usize * n;
            for c in 0..n {
                let top = at(x0, y0, c) * (1.0 - fx) + at(x1, y0, c) * fx;
                let bottom = at(x0, y1, c) * (1.0 - fx) + at(x1, y1, c) * fx;
                out[o + c] = (top * (1.0 - fy) + bottom * fy).round() as u8;
            }
        }
    }
    out
}

/// The PNG at `path` as RGBA rows.
pub(crate) fn load_png(path: &std::path::Path) -> Result<((u32, u32), Vec<u8>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode_png(std::io::BufReader::new(file)).map_err(|e| format!("{}: {e}", path.display()))
}

/// A PNG held in memory as RGBA rows.
pub(crate) fn decode_png_bytes(png: &[u8]) -> Result<((u32, u32), Vec<u8>), String> {
    decode_png(png).map_err(|e| format!("the PNG: {e}"))
}

/// A PNG read from `src` as RGBA rows.
fn decode_png<R: std::io::Read>(src: R) -> Result<((u32, u32), Vec<u8>), String> {
    let mut decoder = png::Decoder::new(src);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let px = &buf[..frame.buffer_size()];
    let rgba: Vec<u8> = match frame.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("palette PNGs are not read".into()),
    };
    Ok(((frame.width, frame.height), rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture_is_read_twice_as_large_in_colour_and_grey_on_white() {
        // 2×1: red, and fully clear.
        let p = prepare(&[255, 0, 0, 255, 0, 0, 0, 0], (2, 1)).unwrap();
        assert_eq!(p.k, 2.0);
        let path = std::env::temp_dir().join(format!("nova-ocr-prep-{}.png", std::process::id()));
        for (png, red) in [(&p.colour, [255, 0, 0, 255]), (&p.grey, [76, 76, 76, 255])] {
            std::fs::write(&path, png).unwrap();
            let ((w, h), rgba) = load_png(&path).unwrap();
            assert_eq!((w, h), (4, 2));
            assert_eq!(&rgba[..4], &red, "red, and its brightness");
            assert_eq!(&rgba[12..16], &[255, 255, 255, 255], "clear is white");
            assert_eq!(decode_png_bytes(png).unwrap(), ((w, h), rgba), "the same from memory as from a file");
        }
        std::fs::remove_file(&path).unwrap();
        assert!(prepare(&[], (0, 0)).is_err());
        assert!(decode_png_bytes(b"not a png").is_err());
        let big = vec![255u8; 2400 * 2 * 4];
        assert_eq!(prepare(&big, (2400, 2)).unwrap().k, 1.0, "a large one as it is");
    }
}
