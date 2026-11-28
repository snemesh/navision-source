// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client side: tiles applied to its copy of a window. Everything the
//! server says is checked first (a rectangle outside the buffer, bytes that
//! do not unpack to the rectangle): a broken or hostile server gets an
//! error, never a panic or an allocation it chose.

use crate::{pack, Rect, Tile};

/// A window's pixels as the client has them: BGRA, premultiplied, rows
/// with no padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// The H.264 stream of the region these pixels follow, if any.
    pub stream: Option<StreamState>,
}

/// Where a region's H.264 stream is on this canvas: its frames go in a
/// chain from a key frame, `seq` by `seq`, all into the key's `rect`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamState {
    pub id: u32,
    /// The last frame taken.
    pub seq: u32,
    pub rect: Rect,
    /// The chain broke (a `Resend` was asked once): the stream's frames are
    /// thrown away until a key of a stream above it.
    pub broken: bool,
}

/// Decodes a region's H.264 stream (VideoToolbox on the Mac, openh264 in
/// tests): it lives next to the canvas, which it is passed to for each tile.
pub trait FrameDecoder {
    /// A key frame of `width` × `height` (its tile's rect): a new session.
    fn start(&mut self, sps: &[u8], pps: &[u8], width: u32, height: u32) -> Result<(), String>;
    /// One frame (its NAL units in AVCC, no SPS/PPS) as BGRA rows of the
    /// session's size, `width * height * 4` bytes.
    fn frame(&mut self, data: &[u8]) -> Result<Vec<u8>, String>;
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ApplyError {
    #[error("tile {0:?} is outside the {1}x{2} buffer")]
    Outside(Rect, u32, u32),
    #[error("tile {0:?} does not unpack: {1}")]
    Unpack(Rect, String),
    #[error("tile {0:?} is not a JPEG of its size: {1}")]
    Jpeg(Rect, String),
    /// An H.264 frame not drawn; `resend` once per broken stream.
    #[error("H.264 tile {rect:?}: {why}")]
    H264 { rect: Rect, why: String, resend: bool },
}

impl ApplyError {
    /// Whether the window must be asked again whole (`Resend`): a lossy
    /// tile that did not decode leaves a hole the next tiles do not fill.
    pub fn asks_resend(&self) -> bool {
        matches!(self, ApplyError::Jpeg(..) | ApplyError::H264 { resend: true, .. })
    }
}

/// `data` as BGRA rows of `rect`, opaque. The size its header names is
/// checked against the tile's before a buffer is made: the server does
/// not choose how much the client allocates.
fn jpeg(rect: Rect, data: &[u8]) -> Result<Vec<u8>, String> {
    use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::BGRA)
        .set_max_width(rect.w as usize)
        .set_max_height(rect.h as usize)
        .set_strict_mode(true);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(data), options);
    decoder.decode_headers().map_err(|e| format!("{e:?}"))?;
    let info = decoder.info().ok_or("no JPEG header")?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    if (w, h) != (rect.w, rect.h) {
        return Err(format!("the JPEG is {w}x{h}"));
    }
    if decoder.output_colorspace() != Some(ColorSpace::BGRA) {
        return Err(format!("the JPEG decodes to {:?}, not BGRA", decoder.output_colorspace()));
    }
    let bgra = decoder.decode().map_err(|e| format!("{e:?}"))?;
    if bgra.len() != rect.w as usize * rect.h as usize * 4 {
        return Err(format!("the JPEG decodes to {} bytes", bgra.len()));
    }
    Ok(bgra)
}

impl Canvas {
    /// A transparent buffer of `width` × `height`, as after a `Size`.
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, pixels: vec![0; width as usize * height as usize * 4], stream: None }
    }

    /// Apply one tile, an H.264 frame through `decoder`; the buffer is
    /// unchanged if it is refused.
    pub fn apply_with(&mut self, tile: &Tile, decoder: &mut dyn FrameDecoder) -> Result<(), ApplyError> {
        let Tile::H264 { rect, stream, seq, sps, pps, data } = tile else {
            return self.apply(tile);
        };
        let (rect, stream, seq) = (*rect, *stream, *seq);
        if !rect.fits(self.width, self.height) {
            return Err(ApplyError::Outside(rect, self.width, self.height));
        }
        let quiet = |why: String| Err(ApplyError::H264 { rect, why, resend: false });
        let key = !sps.is_empty() && !pps.is_empty();
        let bgra = if key {
            if let Some(now) = self.stream.as_ref().filter(|now| stream <= now.id) {
                return quiet(format!("a late key frame of stream {stream}, not above stream {}: thrown away", now.id));
            }
            self.stream = Some(StreamState { id: stream, seq, rect, broken: false });
            decoder.start(sps, pps, rect.w, rect.h).and_then(|()| decoder.frame(data))
        } else {
            match &self.stream {
                Some(now) if now.broken && stream <= now.id => {
                    return quiet(format!("frame {seq} of stream {stream}: stream {} is broken, thrown away", now.id));
                }
                Some(now) if stream != now.id => Err(format!("frame {seq} of stream {stream} while stream {} is open", now.id)),
                Some(now) if now.rect != rect => Err(format!("frame {seq} of stream {stream} is not in the key's {:?}", now.rect)),
                Some(now) if now.seq.checked_add(1) != Some(seq) => Err(format!("frame {seq} of stream {stream} after frame {}", now.seq)),
                Some(_) => decoder.frame(data),
                None => Err(format!("frame {seq} of stream {stream} with no key frame before it")),
            }
        };
        let rows = bgra.and_then(|rows| {
            let want = rect.w as usize * rect.h as usize * 4;
            if rows.len() == want { Ok(rows) } else { Err(format!("the decoder gave {} bytes, not {want}", rows.len())) }
        });
        let rows = match rows {
            Ok(rows) => rows,
            Err(why) => {
                // The first error of a stream: broken, one `Resend`.
                let id = self.stream.as_ref().map_or(stream, |now| now.id.max(stream));
                let now = self.stream.get_or_insert(StreamState { id, seq, rect, broken: true });
                now.id = id;
                now.broken = true;
                return Err(ApplyError::H264 { rect, why, resend: true });
            }
        };
        let stride = self.width as usize * 4;
        for (y, src) in rows.chunks_exact((rect.w as usize * 4).max(1)).enumerate() {
            let start = (rect.y as usize + y) * stride + rect.x as usize * 4;
            self.pixels[start..start + src.len()].copy_from_slice(src);
        }
        if let Some(now) = &mut self.stream {
            now.seq = seq;
        }
        Ok(())
    }

    /// Apply one tile; the buffer is unchanged if it is refused.
    pub fn apply(&mut self, tile: &Tile) -> Result<(), ApplyError> {
        let rect = tile.rect();
        if !rect.fits(self.width, self.height) {
            return Err(ApplyError::Outside(rect, self.width, self.height));
        }
        let stride = self.width as usize * 4;
        let span = |r: Rect, y: u32| {
            let start = (r.y + y) as usize * stride + r.x as usize * 4;
            start..start + r.w as usize * 4
        };
        match tile {
            Tile::Solid { color, .. } => {
                for y in 0..rect.h {
                    self.pixels[span(rect, y)].as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.copy_from_slice(color));
                }
            }
            Tile::Pixels { encoding, data, .. } => {
                let row = rect.w as usize * 4;
                let raw = pack::unpack(*encoding, data, row * rect.h as usize).map_err(|e| ApplyError::Unpack(rect, e))?;
                for (y, src) in raw.chunks_exact(row.max(1)).enumerate() {
                    self.pixels[span(rect, y as u32)].copy_from_slice(src);
                }
            }
            Tile::Jpeg { data, .. } => {
                let row = rect.w as usize * 4;
                let bgra = jpeg(rect, data).map_err(|e| ApplyError::Jpeg(rect, e))?;
                for (y, src) in bgra.chunks_exact(row).enumerate() {
                    self.pixels[span(rect, y as u32)].copy_from_slice(src);
                }
            }
            Tile::H264 { .. } => {
                return Err(ApplyError::H264 { rect, why: "no H.264 decoder for it".into(), resend: true });
            }
            Tile::Moved { from, .. } => {
                let source = Rect::new(from.0, from.1, rect.w, rect.h);
                if !source.fits(self.width, self.height) {
                    return Err(ApplyError::Outside(source, self.width, self.height));
                }
                // Moving down reads rows above, which must not be overwritten first.
                let rows: Box<dyn Iterator<Item = u32>> = if rect.y > source.y { Box::new((0..rect.h).rev()) } else { Box::new(0..rect.h) };
                for y in rows {
                    let to = span(rect, y).start;
                    self.pixels.copy_within(span(source, y), to);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Encoding;

    #[test]
    fn moves_overlap_both_ways() {
        let mut canvas = Canvas::new(1, 4);
        canvas.pixels = (0..16).collect();
        canvas.apply(&Tile::Moved { rect: Rect::new(0, 1, 1, 3), from: (0, 0) }).unwrap();
        assert_eq!(canvas.pixels, [0, 1, 2, 3, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        canvas.pixels = (0..16).collect();
        canvas.apply(&Tile::Moved { rect: Rect::new(0, 0, 1, 3), from: (0, 1) }).unwrap();
        assert_eq!(canvas.pixels, [4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 12, 13, 14, 15]);
    }

    /// `rect` as it reads from `from` in `before`: what a move must give,
    /// whatever the overlap (the client's GPU copy is checked against this
    /// canvas, so the canvas itself must be right on both axes).
    fn moved_from(before: &Canvas, rect: Rect, from: (u32, u32)) -> Canvas {
        let mut want = before.clone();
        let stride = before.width as usize * 4;
        for y in 0..rect.h as usize {
            for x in 0..rect.w as usize {
                let to = (rect.y as usize + y) * stride + (rect.x as usize + x) * 4;
                let src = (from.1 as usize + y) * stride + (from.0 as usize + x) * 4;
                want.pixels[to..to + 4].copy_from_slice(&before.pixels[src..src + 4]);
            }
        }
        want
    }

    fn numbered(width: u32, height: u32) -> Canvas {
        let mut canvas = Canvas::new(width, height);
        canvas.pixels = (0..width * height).flat_map(|i| i.to_le_bytes()).collect();
        canvas
    }

    #[test]
    fn moves_overlap_sideways_and_diagonally() {
        let (w, h) = (37, 23);
        let moves = [
            (Rect::new(0, 0, w - 5, h), (5, 0)),
            (Rect::new(5, 0, w - 5, h), (0, 0)),
            (Rect::new(3, 2, w - 3, h - 2), (0, 0)),
            (Rect::new(0, 0, w - 4, h - 3), (4, 3)),
            (Rect::new(0, 4, w - 6, h - 4), (6, 0)),
            (Rect::new(6, 0, w - 6, h - 4), (0, 4)),
            (Rect::new(10, 5, 8, 6), (12, 6)),
        ];
        for (rect, from) in moves {
            let mut canvas = numbered(w, h);
            let want = moved_from(&canvas, rect, from);
            canvas.apply(&Tile::Moved { rect, from }).unwrap();
            assert!(canvas == want, "a move of {rect:?} from {from:?} is not a copy of what was there");
        }
    }

    #[test]
    fn a_series_of_moves_and_tiles_is_their_copies_in_order() {
        let (w, h) = (64, 48);
        let mut canvas = numbered(w, h);
        let mut want = canvas.clone();
        let series = [
            Tile::Moved { rect: Rect::new(0, 0, w, h - 8), from: (0, 8) },
            Tile::Pixels { rect: Rect::new(0, h - 8, w, 8), encoding: Encoding::Raw, data: vec![7; w as usize * 8 * 4] },
            Tile::Moved { rect: Rect::new(16, 0, w - 16, h), from: (0, 0) },
            Tile::Solid { rect: Rect::new(0, 0, 16, h), color: [1, 2, 3, 4] },
            Tile::Moved { rect: Rect::new(0, 3, w - 2, h - 3), from: (2, 0) },
        ];
        for tile in &series {
            canvas.apply(tile).unwrap();
            match tile {
                Tile::Moved { rect, from } => want = moved_from(&want, *rect, *from),
                other => want.apply(other).unwrap(),
            }
            assert!(canvas == want, "after {:?}", tile.rect());
        }
    }

    #[test]
    fn a_hostile_tile_is_refused_and_changes_nothing() {
        let mut canvas = Canvas::new(8, 8);
        let before = canvas.clone();
        let bad = [
            Tile::Solid { rect: Rect::new(4, 4, 5, 1), color: [1; 4] },
            Tile::Moved { rect: Rect::new(0, 0, 4, 4), from: (6, 0) },
            Tile::Pixels { rect: Rect::new(0, 0, 2, 2), encoding: Encoding::Raw, data: vec![0; 15] },
            Tile::Pixels { rect: Rect::new(0, 0, 2, 2), encoding: Encoding::Zstd, data: vec![1, 2, 3] },
            Tile::Pixels { rect: Rect::new(u32::MAX, 0, 2, 2), encoding: Encoding::Raw, data: vec![] },
        ];
        for tile in bad {
            assert!(canvas.apply(&tile).is_err(), "{tile:?}");
            assert_eq!(canvas, before);
        }
    }

    // ---- T60 ----
    //
    // `Tile::Jpeg { rect, quality, data }` is decoded (`zune-jpeg`) into the
    // window's canvas as BGRA, premultiplied, opaque. A JPEG that does not
    // decode to exactly `rect` (garbage, cut short, another size, a header
    // that names a huge picture) is refused before it is drawn or a buffer
    // of its size is made, the canvas is unchanged, and the error asks for
    // the window again whole (`ApplyError::asks_resend`): the client warns
    // and sends `Resend{id}`, and the window comes back without losses.
    //
    // The fixture is 64 × 48, made by `cjpeg -quality 95 -sample 1x1` from
    // a picture whose left 32 columns are pure red and the right 32 pure
    // blue (the edge on the 8-pixel block grid: no ringing across it).

    const RED_BLUE: &[u8] = include_bytes!("../testdata/red-blue-64x48.jpg");
    const JPEG_W: u32 = 64;
    const JPEG_H: u32 = 48;
    /// How far a decoded channel may be from the source at quality 95.
    const NEAR: u8 = 8;

    fn jpeg(rect: Rect, data: &[u8]) -> Tile {
        Tile::Jpeg { rect, quality: 95, data: data.to_vec() }
    }

    /// A canvas whose every byte is 7: what a tile did not touch stays 7.
    fn sevens(width: u32, height: u32) -> Canvas {
        let mut canvas = Canvas::new(width, height);
        canvas.pixels.fill(7);
        canvas
    }

    fn pixel(canvas: &Canvas, x: u32, y: u32) -> [u8; 4] {
        let at = (y as usize * canvas.width as usize + x as usize) * 4;
        canvas.pixels[at..at + 4].try_into().unwrap()
    }

    fn near(got: [u8; 4], want: [u8; 4]) -> bool {
        got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= NEAR)
    }

    #[test]
    fn jpeg_tile_decodes_into_canvas() {
        let (w, h) = (192, 128);
        let rect = Rect::new(64, 32, JPEG_W, JPEG_H);
        let mut canvas = sevens(w, h);
        canvas.apply(&jpeg(rect, RED_BLUE)).expect("a JPEG of the tile's size decodes into the canvas");
        // Pure red is BGRA [0, 0, 255, 255], pure blue [255, 0, 0, 255]:
        // the decoder gives RGB, the canvas holds BGRA.
        let (red, blue) = ([0, 0, 255, 255], [255, 0, 0, 255]);
        for y in 0..h {
            for x in 0..w {
                let got = pixel(&canvas, x, y);
                let inside = (rect.x..rect.x + rect.w).contains(&x) && (rect.y..rect.y + rect.h).contains(&y);
                if !inside {
                    assert_eq!(got, [7; 4], "({x}, {y}) is outside the tile and stays as it was");
                    continue;
                }
                let want = if x - rect.x < JPEG_W / 2 { red } else { blue };
                assert_eq!(got[3], 255, "({x}, {y}): a JPEG is opaque, alpha 255, got {got:?}");
                assert!(near(got, want), "({x}, {y}): BGRA {got:?}, want about {want:?} (±{NEAR}); red and blue swapped is RGB in a BGRA canvas");
            }
        }
    }

    #[test]
    fn a_jpeg_tile_at_the_corner_of_the_buffer_fits() {
        let mut canvas = sevens(JPEG_W, JPEG_H);
        canvas.apply(&jpeg(Rect::new(0, 0, JPEG_W, JPEG_H), RED_BLUE)).expect("a JPEG the size of the whole buffer");
        assert!(near(pixel(&canvas, 0, 0), [0, 0, 255, 255]), "top left is red: {:?}", pixel(&canvas, 0, 0));
        assert!(near(pixel(&canvas, JPEG_W - 1, JPEG_H - 1), [255, 0, 0, 255]), "bottom right is blue: {:?}", pixel(&canvas, JPEG_W - 1, JPEG_H - 1));
    }

    /// `RED_BLUE` with the size its header (SOF0) names set to `w` × `h`.
    fn naming_size(w: u16, h: u16) -> Vec<u8> {
        let mut bytes = RED_BLUE.to_vec();
        let sof = bytes.windows(2).position(|m| m == [0xFF, 0xC0]).expect("the fixture is a baseline JPEG");
        // FF C0, length (2), precision (1), height (2), width (2).
        bytes[sof + 5..sof + 7].copy_from_slice(&h.to_be_bytes());
        bytes[sof + 7..sof + 9].copy_from_slice(&w.to_be_bytes());
        bytes
    }

    #[test]
    fn bad_jpeg_asks_resend() {
        let rect = Rect::new(16, 8, JPEG_W, JPEG_H);
        let bad: [(&str, Tile); 7] = [
            ("not a JPEG", jpeg(rect, &[0x13; 500])),
            ("no bytes", jpeg(rect, &[])),
            ("cut short", jpeg(rect, &RED_BLUE[..RED_BLUE.len() / 2])),
            ("a JPEG bigger than its tile", jpeg(Rect::new(16, 8, JPEG_W - 8, JPEG_H), RED_BLUE)),
            ("a JPEG smaller than its tile", jpeg(Rect::new(16, 8, JPEG_W, JPEG_H + 8), RED_BLUE)),
            ("width and height swapped", jpeg(Rect::new(16, 8, JPEG_H, JPEG_W), RED_BLUE)),
            // Decoded as it says, this would be a 17 GB buffer the server chose.
            ("a header naming 65535 × 65535", jpeg(rect, &naming_size(u16::MAX, u16::MAX))),
        ];
        for (what, tile) in bad {
            let mut canvas = sevens(128, 96);
            let before = canvas.clone();
            let err = canvas.apply(&tile).expect_err(what);
            assert!(err.asks_resend(), "{what}: a JPEG that does not decode asks for the window again whole (Resend), got {err:?}");
            assert_eq!(canvas, before, "{what}: the canvas is unchanged");
            let said = err.to_string();
            assert!(said.contains(&format!("{:?}", tile.rect())), "{what}: the warning names the tile, got {said:?}");
        }
    }

    #[test]
    fn a_jpeg_tile_outside_the_buffer_is_refused_and_changes_nothing() {
        for rect in [Rect::new(1, 0, JPEG_W, JPEG_H), Rect::new(0, 1, JPEG_W, JPEG_H), Rect::new(u32::MAX, 0, JPEG_W, JPEG_H)] {
            let mut canvas = sevens(JPEG_W, JPEG_H);
            let before = canvas.clone();
            assert_eq!(canvas.apply(&jpeg(rect, RED_BLUE)), Err(ApplyError::Outside(rect, JPEG_W, JPEG_H)), "{rect:?}");
            assert_eq!(canvas, before);
        }
    }

    #[test]
    fn after_a_bad_jpeg_the_next_tiles_still_apply() {
        let rect = Rect::new(0, 0, JPEG_W, JPEG_H);
        let mut canvas = sevens(JPEG_W, JPEG_H);
        assert!(canvas.apply(&jpeg(rect, &RED_BLUE[..100])).is_err());
        canvas.apply(&jpeg(rect, RED_BLUE)).expect("a good JPEG after a bad one");
        assert!(near(pixel(&canvas, 40, 10), [255, 0, 0, 255]), "{:?}", pixel(&canvas, 40, 10));
        canvas.apply(&Tile::Solid { rect: Rect::new(0, 0, 8, 8), color: [1, 2, 3, 4] }).unwrap();
        assert_eq!(pixel(&canvas, 3, 3), [1, 2, 3, 4]);
    }
}

// У3a: the H.264 stream on the client (`apply/u3a.rs`).
#[cfg(test)]
mod u3a;
