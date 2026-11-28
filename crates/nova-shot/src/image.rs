// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The picture: PNG out, any picture `nova-image` reads in ([`load`]; a
//! picture that is not a PNG is written beside itself, [`marked_path`]), smaller copies of a part of it (past its
//! edges too, where the canvas grew), and the colour of its edge.

use crate::geom::RectF;
use std::path::Path;

/// RGBA rows, premultiplied (a screenshot is opaque: the same).
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image {}×{}", self.width, self.height)
    }
}

impl Image {
    /// The whole picture as a rectangle.
    pub fn rect(&self) -> RectF {
        RectF::new(0.0, 0.0, self.width as f32, self.height as f32)
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

/// The size of the PNG at `path`, from its header alone.
pub fn png_size(path: &Path) -> Result<(u32, u32), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().map_err(|e| format!("{}: {e}", path.display()))?;
    let info = reader.info();
    Ok((info.width, info.height))
}

/// The PNG at `path` as premultiplied RGBA, whatever colours it was stored in.
/// No limit on pixels but the PNG library's own (64 MiB of them).
pub fn load_png(path: &Path) -> Result<Image, String> {
    let shown = path.display();
    let file = std::fs::File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let (width, height, mut rgba) = nova_image::read_png(std::io::BufReader::new(file), u64::MAX).map_err(|e| format!("{shown}: {e}"))?;
    nova_image::premultiply(&mut rgba);
    Ok(Image { width, height, rgba })
}

/// Pictures of more pixels are not opened (a small file can claim a huge one).
const MAX_PIXELS: u64 = 120_000_000;

/// The picture at `path` as premultiplied RGBA: a PNG, or a JPEG (turned
/// upright), WebP, GIF or SVG.
pub fn load(path: &Path) -> Result<Image, String> {
    let shown = path.display();
    let bytes = std::fs::read(path).map_err(|e| format!("{shown}: {e}"))?;
    let (width, height, mut rgba) = nova_image::decode(&bytes, MAX_PIXELS).map_err(|e| format!("{shown}: {e}"))?;
    nova_image::premultiply(&mut rgba);
    Ok(Image { width, height, rgba })
}

/// Whether the file at `path` is a PNG (its first bytes say so): marks are
/// written over it, any other picture stays as it was ([`marked_path`]).
pub fn is_png(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 8];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && nova_image::kind(&head) == Some("image/png")
}

/// `name (пометки).png` next to the picture, never over another file:
/// where a marked-up copy of a picture goes when it is not written over.
pub fn marked_path(source: &Path) -> std::path::PathBuf {
    let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Снимок".into());
    let dir = source.parent().map(Path::to_path_buf).unwrap_or_default();
    (1..1000)
        .map(|n| if n == 1 { dir.join(format!("{stem} (пометки).png")) } else { dir.join(format!("{stem} (пометки {n}).png")) })
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(format!("{stem} (пометки).png")))
}

/// Premultiplied RGBA as a PNG (straight alpha, as PNG stores it).
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut straight = rgba.to_vec();
    for p in straight.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&straight).map_err(|e| e.to_string())?;
    drop(writer);
    Ok(out)
}

/// `region` of the picture (its pixels) as `tw`×`th` pixels, each the
/// average of what it covers: the picture as the window shows it.
pub fn shrink(img: &Image, region: RectF, tw: u32, th: u32) -> Vec<u8> {
    let (tw, th) = (tw.max(1), th.max(1));
    // At least a pixel from the far edge: a pixel of the picture is always read.
    let x0 = region.x.clamp(0.0, (img.width as f32 - 1.0).max(0.0));
    let y0 = region.y.clamp(0.0, (img.height as f32 - 1.0).max(0.0));
    let rw = region.w.clamp(1.0, (img.width as f32 - x0).max(1.0));
    let rh = region.h.clamp(1.0, (img.height as f32 - y0).max(1.0));
    let mut out = vec![0u8; (tw * th * 4) as usize];
    let col = |i: u32, n: u32, start: f32, len: f32, max: u32| {
        let a = (start + i as f32 * len / n as f32).floor() as u32;
        let b = ((start + (i + 1) as f32 * len / n as f32).ceil() as u32).max(a + 1);
        (a.min(max - 1), b.min(max))
    };
    for ty in 0..th {
        let (sy0, sy1) = col(ty, th, y0, rh, img.height);
        for tx in 0..tw {
            let (sx0, sx1) = col(tx, tw, x0, rw, img.width);
            let mut sum = [0u32; 4];
            for y in sy0..sy1 {
                let row = ((y * img.width) * 4) as usize;
                for p in img.rgba[row + (sx0 * 4) as usize..row + (sx1 * 4) as usize].as_chunks::<4>().0 {
                    for k in 0..4 {
                        sum[k] += p[k] as u32;
                    }
                }
            }
            let n = ((sy1 - sy0) * (sx1 - sx0)).max(1);
            let o = ((ty * tw + tx) * 4) as usize;
            for k in 0..4 {
                out[o + k] = ((sum[k] + n / 2) / n) as u8;
            }
        }
    }
    out
}

/// `region` (picture pixels, which may reach past the picture) as
/// `tw`×`th` pixels, each the average of what it covers; past the
/// picture's edges, `backdrop` (premultiplied).
pub fn shrink_on(img: &Image, region: RectF, tw: u32, th: u32, backdrop: [u8; 4]) -> Vec<u8> {
    let inside = region.x >= 0.0 && region.y >= 0.0 && region.x + region.w <= img.width as f32 && region.y + region.h <= img.height as f32;
    if inside {
        return shrink(img, region, tw, th);
    }
    let (tw, th) = (tw.max(1), th.max(1));
    let (rw, rh) = (region.w.max(1.0), region.h.max(1.0));
    // The source pixels a target pixel covers, in whole pixels, maybe off the picture.
    let span = |i: u32, n: u32, start: f32, len: f32| {
        let a = (start + i as f32 * len / n as f32).floor() as i64;
        let b = ((start + (i + 1) as f32 * len / n as f32).ceil() as i64).max(a + 1);
        (a, b)
    };
    let (w, h) = (img.width as i64, img.height as i64);
    let mut out = vec![0u8; (tw * th * 4) as usize];
    for ty in 0..th {
        let (sy0, sy1) = span(ty, th, region.y, rh);
        let (iy0, iy1) = (sy0.clamp(0, h), sy1.clamp(0, h));
        for tx in 0..tw {
            let (sx0, sx1) = span(tx, tw, region.x, rw);
            let (ix0, ix1) = (sx0.clamp(0, w), sx1.clamp(0, w));
            let mut sum = [0u64; 4];
            for y in iy0..iy1 {
                let row = (y * w * 4) as usize;
                for p in img.rgba[row + (ix0 * 4) as usize..row + (ix1 * 4) as usize].as_chunks::<4>().0 {
                    for k in 0..4 {
                        sum[k] += p[k] as u64;
                    }
                }
            }
            let all = ((sy1 - sy0) * (sx1 - sx0)) as u64;
            let off = all - ((iy1 - iy0).max(0) * (ix1 - ix0).max(0)) as u64;
            let o = ((ty * tw + tx) * 4) as usize;
            for k in 0..4 {
                out[o + k] = ((sum[k] + off * backdrop[k] as u64 + all / 2) / all) as u8;
            }
        }
    }
    out
}

/// The colour most of the picture's edge has (premultiplied): what fills
/// the canvas past it, so a grown screenshot looks as if it went on.
pub fn border_colour(img: &Image) -> [u8; 4] {
    if img.width == 0 || img.height == 0 {
        return [255, 255, 255, 255];
    }
    let (w, h) = (img.width, img.height);
    let edge = (0..w).flat_map(|x| [(x, 0), (x, h - 1)]).chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]));
    // Colours by 16 levels a channel; the most common, then its average.
    let mut buckets: std::collections::HashMap<u16, ([u64; 4], u64)> = std::collections::HashMap::new();
    for (x, y) in edge {
        let p = img.pixel(x, y);
        let key = ((p[0] as u16 >> 4) << 12) | ((p[1] as u16 >> 4) << 8) | ((p[2] as u16 >> 4) << 4) | (p[3] as u16 >> 4);
        let (sum, n) = buckets.entry(key).or_default();
        for k in 0..4 {
            sum[k] += p[k] as u64;
        }
        *n += 1;
    }
    let (sum, n) = buckets.into_values().max_by_key(|(_, n)| *n).unwrap_or(([255; 4], 1));
    sum.map(|s| ((s + n / 2) / n) as u8)
}

/// The average colour of `r` (picture pixels), clipped to the picture.
pub fn average(img: &Image, r: RectF) -> [u8; 4] {
    let x0 = r.x.max(0.0).floor() as u32;
    let y0 = r.y.max(0.0).floor() as u32;
    let x1 = ((r.x + r.w).ceil().max(0.0) as u32).min(img.width);
    let y1 = ((r.y + r.h).ceil().max(0.0) as u32).min(img.height);
    if x1 <= x0 || y1 <= y0 {
        return [0, 0, 0, 0];
    }
    let mut sum = [0u64; 4];
    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.pixel(x, y);
            for k in 0..4 {
                sum[k] += p[k] as u64;
            }
        }
    }
    let n = ((y1 - y0) * (x1 - x0)) as u64;
    sum.map(|s| ((s + n / 2) / n) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_picture_opens_and_one_that_is_no_png_is_marked_up_beside_itself() {
        let dir = std::env::temp_dir().join(format!("nova-shot-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("Схема.svg");
        std::fs::write(&svg, br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="blue"/></svg>"#).unwrap();
        let img = load(&svg).unwrap();
        assert_eq!((img.width, img.height, img.pixel(0, 0)), (2048, 1024, [0, 0, 255, 255]));
        assert!(!is_png(&svg));
        assert_eq!(marked_path(&svg), dir.join("Схема (пометки).png"));
        std::fs::write(dir.join("Схема (пометки).png"), encode_png(1, 1, &[0, 0, 0, 255]).unwrap()).unwrap();
        assert!(is_png(&dir.join("Схема (пометки).png")));
        assert_eq!(marked_path(&svg), dir.join("Схема (пометки 2).png"), "never over another file");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn checker() -> Image {
        // 4×2: black and white columns.
        let rgba = (0..8).flat_map(|i| if i % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        Image { width: 4, height: 2, rgba }
    }

    #[test]
    fn pngs_round_trip() {
        let img = checker();
        let png = encode_png(4, 2, &img.rgba).unwrap();
        let path = std::env::temp_dir().join(format!("nova-shot-img-{}.png", std::process::id()));
        std::fs::write(&path, &png).unwrap();
        assert_eq!(png_size(&path).unwrap(), (4, 2));
        let back = load_png(&path).unwrap();
        assert_eq!((back.width, back.height), (4, 2));
        assert_eq!(back.rgba, img.rgba);
        std::fs::remove_file(&path).unwrap();
    }

    /// A PNG of one pixel `px` of `color` at `depth`, with `trns` when given (a palette of one colour for Indexed).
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

    /// Every colour type, a palette and 16 bits come out as premultiplied RGBA; a broken file
    /// says its path and the library's words.
    #[test]
    fn a_png_of_any_colour_type_loads_premultiplied() {
        use png::{BitDepth::*, ColorType::*};
        let path = std::env::temp_dir().join(format!("nova-shot-kinds-{}.png", std::process::id()));
        // Colour type, depth, pixel, transparency, and the pixel it loads as.
        type Case = (png::ColorType, png::BitDepth, &'static [u8], Option<&'static [u8]>, [u8; 4]);
        let cases: [Case; 7] = [
            (Rgba, Eight, &[200, 100, 50, 128], None, [100, 50, 25, 128]),
            (Rgb, Eight, &[200, 100, 50], None, [200, 100, 50, 255]),
            (GrayscaleAlpha, Eight, &[200, 64], None, [50, 50, 50, 64]),
            (Grayscale, Eight, &[9], None, [9, 9, 9, 255]),
            (Indexed, Eight, &[0], None, [200, 100, 50, 255]),
            (Indexed, Eight, &[0], Some(&[128]), [100, 50, 25, 128]),
            (Rgba, Sixteen, &[200, 1, 100, 2, 50, 3, 128, 4], None, [100, 50, 25, 128]),
        ];
        for (color, depth, px, trns, want) in cases {
            std::fs::write(&path, png_of(color, depth, px, trns)).unwrap();
            let img = load_png(&path).unwrap();
            assert_eq!((img.width, img.height, img.pixel(0, 0)), (1, 1, want), "{color:?} {depth:?} {trns:?}");
        }
        let png = png_of(Rgb, Eight, &[1, 2, 3], None);
        std::fs::write(&path, &png[..30]).unwrap();
        assert_eq!(load_png(&path).unwrap_err(), format!("{}: unexpected end of file", path.display()));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn past_the_edge_is_the_backdrop_and_the_edge_colour_is_the_commonest() {
        let img = checker();
        let red = [200, 0, 0, 255];
        // The picture's 4×2 in the middle of 8×2: two backdrop columns each side.
        let px = shrink_on(&img, RectF::new(-2.0, 0.0, 8.0, 2.0), 8, 2, red);
        assert_eq!(&px[..4], &red);
        assert_eq!(&px[8..12], &[0, 0, 0, 255], "the picture's first column");
        assert_eq!(&px[28..32], &red);
        // Shrunk: a pixel half on the picture is a mix.
        let half = shrink_on(&img, RectF::new(-2.0, 0.0, 4.0, 2.0), 1, 1, [0, 0, 0, 0]);
        assert!(half[3] > 100 && half[3] < 160, "{half:?}");
        assert_eq!(shrink_on(&img, img.rect(), 2, 1, red), shrink(&img, img.rect(), 2, 1), "inside: as shrink");
        // Three of four sides white: white.
        let mut framed = Image { width: 10, height: 10, rgba: [255u8; 400].to_vec() };
        for y in 0..10 {
            let i = (y * 10 * 4) as usize;
            framed.rgba[i..i + 4].copy_from_slice(&[10, 10, 10, 255]);
        }
        assert_eq!(border_colour(&framed), [255, 255, 255, 255]);
    }

    #[test]
    fn shrinking_averages_and_regions_cut() {
        let img = checker();
        assert_eq!(shrink(&img, img.rect(), 2, 1), vec![128, 128, 128, 255, 128, 128, 128, 255]);
        // The right half's first column is black.
        assert_eq!(&shrink(&img, RectF::new(2.0, 0.0, 1.0, 2.0), 1, 1), &[0, 0, 0, 255]);
        assert_eq!(average(&img, RectF::new(0.0, 0.0, 2.0, 2.0)), [128, 128, 128, 255]);
        assert_eq!(average(&img, RectF::new(10.0, 10.0, 2.0, 2.0)), [0, 0, 0, 0], "off the picture");
    }

    /// A region inside the picture but less than a pixel from its right
    /// edge reads the last pixel.
    #[test]
    fn shrink_near_the_far_edge_reads_the_last_pixel() {
        let img = checker();
        assert_eq!(&shrink(&img, RectF::new(3.5, 0.0, 0.5, 1.0), 1, 1), &[255, 255, 255, 255]);
        assert_eq!(&shrink(&img, RectF::new(0.0, 1.5, 1.0, 0.5), 1, 1), &[0, 0, 0, 255]);
    }
}
