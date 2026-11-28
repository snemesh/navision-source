// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A recording's picture at any of its frames: a key frame, then each
//! changed part drawn over it in turn — what the player does on its
//! canvas, here in memory to save single frames as whole pictures and to
//! tell how much of the picture each frame really changed.

use crate::index::Entry;
use std::path::Path;

/// The picture as of the last frame drawn, 8-bit RGB rows.
#[derive(Default, Clone)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Canvas {
    /// Draw frame `entry` of the folder `dir` → the share of the picture
    /// whose pixels it changed (1 when the picture's size changed).
    pub fn draw(&mut self, dir: &Path, entry: &Entry) -> Result<f64, String> {
        let png = std::fs::read(dir.join(&entry.file)).map_err(|e| format!("{}: {e}", entry.file))?;
        let (w, h, rgb) = decode(&png).map_err(|e| format!("{}: {e}", entry.file))?;
        Ok(self.paste(entry, w, h, &rgb))
    }

    /// [`Canvas::draw`] with the frame's pixels at hand.
    pub fn paste(&mut self, entry: &Entry, w: u32, h: u32, rgb: &[u8]) -> f64 {
        if entry.key && (w, h) != (self.width, self.height) {
            *self = Canvas { width: w, height: h, rgb: rgb.to_vec() };
            return 1.0;
        }
        let mut changed = 0u64;
        // A part reaching past the picture is cut at its edge.
        let cols = w.min(self.width.saturating_sub(entry.x));
        if cols == 0 {
            // All of it lies past the right edge: nothing to draw, and its
            // place in the last row would be past the picture's end.
            return 0.0;
        }
        for row in 0..h.min(self.height.saturating_sub(entry.y)) {
            let src = &rgb[(row * w * 3) as usize..][..(cols * 3) as usize];
            let at = (((entry.y + row) * self.width + entry.x) * 3) as usize;
            let dst = &mut self.rgb[at..at + src.len()];
            changed += dst.as_chunks::<3>().0.iter().zip(src.as_chunks::<3>().0).filter(|(a, b)| a != b).count() as u64;
            dst.copy_from_slice(src);
        }
        changed as f64 / (self.width.max(1) as f64 * self.height.max(1) as f64)
    }

    /// The share of the picture that differs from `other` of the same size
    /// (1 when the sizes differ).
    pub fn differs(&self, other: &Canvas) -> f64 {
        if (self.width, self.height) != (other.width, other.height) {
            return 1.0;
        }
        let n = self.rgb.as_chunks::<3>().0.iter().zip(other.rgb.as_chunks::<3>().0).filter(|(a, b)| a != b).count();
        n as f64 / (self.width.max(1) as f64 * self.height.max(1) as f64)
    }

    /// The picture as a PNG file at `path`.
    pub fn save(&self, path: &Path) -> Result<u64, String> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, self.width, self.height);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        enc.write_header().and_then(|mut w| w.write_image_data(&self.rgb)).map_err(|e| format!("{}: {e}", path.display()))?;
        std::fs::write(path, &out).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(out.len() as u64)
    }
}

/// A frame's PNG as RGB rows (an RGBA one loses its alpha).
fn decode(png: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(info.buffer_size());
    let rgb = match info.color_type {
        png::ColorType::Rgb => buf,
        png::ColorType::Rgba => buf.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g]).collect(),
        png::ColorType::GrayscaleAlpha => buf.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0]]).collect(),
        png::ColorType::Indexed => return Err("an indexed PNG was not expanded".into()),
    };
    Ok((info.width, info.height, rgb))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(x: u32, y: u32, w: u32, h: u32, key: bool) -> Entry {
        Entry { t: 0, file: String::new(), x, y, w, h, key }
    }

    fn solid(w: u32, h: u32, px: [u8; 3]) -> Vec<u8> {
        px.repeat((w * h) as usize)
    }

    #[test]
    fn parts_are_drawn_over_the_key_frame() {
        let mut c = Canvas::default();
        assert_eq!(c.paste(&entry(0, 0, 4, 4, true), 4, 4, &solid(4, 4, [0, 0, 0])), 1.0);
        let share = c.paste(&entry(1, 1, 2, 2, false), 2, 2, &solid(2, 2, [9, 9, 9]));
        assert_eq!(share, 4.0 / 16.0);
        assert_eq!(&c.rgb[(4 + 1) * 3..][..3], &[9, 9, 9]);
        assert_eq!(&c.rgb[..3], &[0, 0, 0]);
        // The same part again changes nothing; one past the edge is cut.
        assert_eq!(c.paste(&entry(1, 1, 2, 2, false), 2, 2, &solid(2, 2, [9, 9, 9])), 0.0);
        assert_eq!(c.paste(&entry(3, 3, 2, 2, false), 2, 2, &solid(2, 2, [5, 5, 5])), 1.0 / 16.0);
        let before = c.clone();
        c.paste(&entry(0, 0, 4, 4, true), 4, 4, &solid(4, 4, [0, 0, 0]));
        assert_eq!(c.differs(&before), 5.0 / 16.0, "a key frame of the same size is compared too");
    }

    #[test]
    fn a_saved_picture_reads_back() {
        let dir = std::env::temp_dir().join(format!("nova-record-canvas-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = Canvas { width: 3, height: 2, rgb: (0..18).collect() };
        c.save(&dir.join("f.png")).unwrap();
        let mut back = Canvas::default();
        back.draw(&dir, &Entry { file: "f.png".into(), ..entry(0, 0, 3, 2, true) }).unwrap();
        assert_eq!(back.rgb, c.rgb);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A part whose place lies past the right edge (a damaged or hand-edited
    /// index) draws nothing; it used to panic and end the digest.
    #[test]
    fn a_part_past_the_right_edge_draws_nothing() {
        let mut c = Canvas::default();
        c.paste(&entry(0, 0, 4, 3, true), 4, 3, &solid(4, 3, [0, 0, 0]));
        let before = c.rgb.clone();
        assert_eq!(c.paste(&entry(5, 2, 1, 1, false), 1, 1, &solid(1, 1, [9, 9, 9])), 0.0);
        assert_eq!(c.paste(&entry(4, 2, 1, 1, false), 1, 1, &solid(1, 1, [9, 9, 9])), 0.0, "at the edge itself too");
        assert_eq!(c.rgb, before);
    }
}
