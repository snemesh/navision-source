// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An animated PNG of a recording, made without decoding a pixel: every
//! frame already is a PNG of the same kind (8-bit RGB, not interlaced),
//! and an APNG frame is that PNG's compressed data under another chunk
//! name. A key frame covers the picture; a changed part is drawn over the
//! frame before at its place (`fcTL` offset, dispose none, blend source).
//! Delays are the real time between frames, as recorded.

use crate::index::Entry;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
/// Browsers show shorter delays as 100 ms.
const MIN_DELAY_MS: u64 = 20;
/// How long the last frame stays when the recording ended right after it.
const LAST_DELAY_MS: u64 = 1000;

/// What a frame's PNG says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: u8,
    pub interlaced: bool,
    /// The image data of all its `IDAT` chunks, still compressed.
    pub data: Vec<u8>,
}

/// The header and image data of a PNG file.
pub fn parse(png: &[u8]) -> Result<Frame, String> {
    if png.len() < 8 || png[..8] != SIGNATURE {
        return Err("not a PNG".into());
    }
    let (mut pos, mut header, mut data) = (8, None, Vec::new());
    while pos + 12 <= png.len() {
        let len = u32::from_be_bytes(png[pos..pos + 4].try_into().expect("4 bytes")) as usize;
        let kind = &png[pos + 4..pos + 8];
        let body = png.get(pos + 8..pos + 8 + len).ok_or("a chunk runs past the end")?;
        match kind {
            b"IHDR" if len == 13 => {
                let be = |i: usize| u32::from_be_bytes(body[i..i + 4].try_into().expect("4 bytes"));
                header = Some((be(0), be(4), body[8], body[9], body[12] != 0));
            }
            b"IDAT" => data.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    let (width, height, bit_depth, color_type, interlaced) = header.ok_or("no IHDR")?;
    if data.is_empty() {
        return Err("no image data".into());
    }
    Ok(Frame { width, height, bit_depth, color_type, interlaced, data })
}

/// `ms` as an APNG delay fraction: thousandths while they fit, coarser
/// for long pauses.
pub fn delay(ms: u64) -> (u16, u16) {
    for den in [1000u64, 100, 10, 1] {
        let num = (ms * den).div_ceil(1000);
        if num <= u16::MAX as u64 {
            return (num as u16, den as u16);
        }
    }
    (u16::MAX, 1)
}

/// How long each frame stays: until the next one, the last until `end_ms`
/// (the end of the recording).
pub fn delays(entries: &[Entry], end_ms: u64) -> Vec<u64> {
    let mut out: Vec<u64> = entries.windows(2).map(|w| w[1].t.saturating_sub(w[0].t)).collect();
    if let Some(last) = entries.last() {
        let tail = end_ms.saturating_sub(last.t);
        out.push(if tail < MIN_DELAY_MS { LAST_DELAY_MS } else { tail });
    }
    out.into_iter().map(|d| d.max(MIN_DELAY_MS)).collect()
}

/// Writes an APNG frame by frame.
pub struct Writer<W: Write> {
    out: W,
    width: u32,
    height: u32,
    /// Frames announced in `acTL`, and still to come.
    left: u32,
    /// Shared by `fcTL` and `fdAT` chunks.
    seq: u32,
    /// Bit depth and colour type, from the first frame.
    kind: Option<(u8, u8)>,
    written: u64,
}

impl<W: Write> Writer<W> {
    /// An APNG of `frames` frames on a `width`×`height` picture.
    pub fn new(out: W, width: u32, height: u32, frames: u32) -> Self {
        Self { out, width, height, left: frames, seq: 0, kind: None, written: 0 }
    }

    /// The next frame: `entry` says where it goes, `png` is its file,
    /// shown for `delay_ms`. The first must be a key frame.
    pub fn frame(&mut self, entry: &Entry, png: &[u8], delay_ms: u64) -> Result<(), String> {
        let f = parse(png)?;
        if self.left == 0 {
            return Err("more frames than announced".into());
        }
        if (f.width, f.height) != (entry.w, entry.h) || f.interlaced {
            return Err(format!("{}: {}×{} is not the {}×{} of the index (or it is interlaced)", entry.file, f.width, f.height, entry.w, entry.h));
        }
        if entry.x.checked_add(f.width).is_none_or(|r| r > self.width) || entry.y.checked_add(f.height).is_none_or(|b| b > self.height) {
            return Err(format!("{}: off the picture", entry.file));
        }
        let first = self.kind.is_none();
        match self.kind {
            None if !(entry.key && (f.width, f.height) == (self.width, self.height)) => return Err("the first frame must be a whole one".into()),
            None => {
                self.kind = Some((f.bit_depth, f.color_type));
                self.out.write_all(&SIGNATURE).map_err(io)?;
                self.written += 8;
                let mut ihdr = Vec::with_capacity(13);
                ihdr.extend_from_slice(&self.width.to_be_bytes());
                ihdr.extend_from_slice(&self.height.to_be_bytes());
                ihdr.extend_from_slice(&[f.bit_depth, f.color_type, 0, 0, 0]);
                self.chunk(b"IHDR", &ihdr)?;
                let mut actl = self.left.to_be_bytes().to_vec();
                actl.extend_from_slice(&0u32.to_be_bytes()); // loop forever
                self.chunk(b"acTL", &actl)?;
            }
            Some(kind) if kind != (f.bit_depth, f.color_type) => return Err(format!("{}: another kind of PNG than the first frame", entry.file)),
            Some(_) => {}
        }
        let (num, den) = delay(delay_ms);
        let mut fctl = Vec::with_capacity(26);
        fctl.extend_from_slice(&self.seq.to_be_bytes());
        for v in [f.width, f.height, entry.x, entry.y] {
            fctl.extend_from_slice(&v.to_be_bytes());
        }
        fctl.extend_from_slice(&num.to_be_bytes());
        fctl.extend_from_slice(&den.to_be_bytes());
        fctl.extend_from_slice(&[0, 0]); // dispose none, blend source
        self.seq += 1;
        self.chunk(b"fcTL", &fctl)?;
        if first {
            self.chunk(b"IDAT", &f.data)?;
        } else {
            let mut fdat = Vec::with_capacity(4 + f.data.len());
            fdat.extend_from_slice(&self.seq.to_be_bytes());
            fdat.extend_from_slice(&f.data);
            self.seq += 1;
            self.chunk(b"fdAT", &fdat)?;
        }
        self.left -= 1;
        Ok(())
    }

    /// End the file → the writer and the bytes written.
    pub fn finish(mut self) -> Result<(W, u64), String> {
        if self.left > 0 || self.kind.is_none() {
            return Err(format!("{} announced frame(s) missing", self.left));
        }
        self.chunk(b"IEND", &[])?;
        self.out.flush().map_err(io)?;
        Ok((self.out, self.written))
    }

    fn chunk(&mut self, kind: &[u8; 4], data: &[u8]) -> Result<(), String> {
        let mut crc = crc32fast::Hasher::new();
        crc.update(kind);
        crc.update(data);
        let len = u32::try_from(data.len()).map_err(|_| "a chunk over 4 GB")?;
        self.out.write_all(&len.to_be_bytes()).map_err(io)?;
        self.out.write_all(kind).map_err(io)?;
        self.out.write_all(data).map_err(io)?;
        self.out.write_all(&crc.finalize().to_be_bytes()).map_err(io)?;
        self.written += 12 + data.len() as u64;
        Ok(())
    }
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

/// What [`assemble`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assembled {
    Written { frames: usize, bytes: u64 },
    /// The frames add up to more than the limit: no APNG.
    TooLarge { bytes: u64 },
    /// No frame to show.
    Empty,
}

/// The frames of the folder `dir` (`entries`, from its index) as an APNG
/// at `out`; the last frame stays until `end_ms`. Frames from a key frame
/// of another size on (the monitor changed its mode) are left out: an
/// APNG has one size. Nothing is written when the frames add up to more
/// than `limit` bytes.
pub fn assemble(dir: &Path, entries: &[Entry], end_ms: u64, out: &Path, limit: u64) -> Result<Assembled, String> {
    let Some(first) = entries.first() else { return Ok(Assembled::Empty) };
    let (w, h) = (first.w, first.h);
    let same = entries.iter().position(|e| e.key && (e.w, e.h) != (w, h)).unwrap_or(entries.len());
    let entries = &entries[..same];
    let bytes: u64 = entries.iter().map(|e| std::fs::metadata(dir.join(&e.file)).map_or(0, |m| m.len())).sum();
    if bytes > limit {
        return Ok(Assembled::TooLarge { bytes });
    }
    let partial = out.with_extension("apng.part");
    let file = File::create(&partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    let mut writer = Writer::new(BufWriter::new(file), w, h, entries.len() as u32);
    let written = (|| {
        for (e, d) in entries.iter().zip(delays(entries, end_ms)) {
            let png = std::fs::read(dir.join(&e.file)).map_err(|err| format!("{}: {err}", e.file))?;
            writer.frame(e, &png, d)?;
        }
        writer.finish()
    })();
    match written {
        Ok((_, bytes)) => {
            std::fs::rename(&partial, out).map_err(|e| format!("{}: {e}", out.display()))?;
            Ok(Assembled::Written { frames: entries.len(), bytes })
        }
        Err(err) => {
            let _ = std::fs::remove_file(&partial);
            Err(err)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An 8-bit RGB PNG of `w`×`h` in one colour.
    pub(crate) fn solid(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let pixels: Vec<u8> = rgb.iter().copied().cycle().take((w * h * 3) as usize).collect();
        enc.write_header().unwrap().write_image_data(&pixels).unwrap();
        out
    }

    fn entry(t: u64, (x, y, w, h): (u32, u32, u32, u32), key: bool) -> Entry {
        Entry { t, file: Entry::file_name(t), x, y, w, h, key }
    }

    #[test]
    fn delays_are_the_time_to_the_next_frame() {
        let e = [entry(0, (0, 0, 4, 3), true), entry(125, (0, 0, 1, 1), false), entry(5125, (0, 0, 1, 1), false)];
        assert_eq!(delays(&e, 6000), [125, 5000, 875]);
        assert_eq!(delays(&e, 5125), [125, 5000, LAST_DELAY_MS], "a recording that stopped at its last frame");
        assert_eq!(delay(125), (125, 1000));
        assert_eq!(delay(70_000), (7000, 100), "a long pause in hundredths");
        assert_eq!(delay(10_000_000), (10_000, 1));
    }

    #[test]
    fn frames_become_an_animated_png_that_decodes() {
        let frames = [
            (entry(0, (0, 0, 4, 3), true), solid(4, 3, [255, 0, 0])),
            (entry(125, (1, 1, 2, 2), false), solid(2, 2, [0, 255, 0])),
            (entry(1250, (3, 0, 1, 1), false), solid(1, 1, [0, 0, 255])),
        ];
        let mut w = Writer::new(Vec::new(), 4, 3, 3);
        let ds = delays(&frames.iter().map(|(e, _)| e.clone()).collect::<Vec<_>>(), 2000);
        for ((e, png), d) in frames.iter().zip(ds) {
            w.frame(e, png, d).unwrap();
        }
        let (apng, bytes) = w.finish().unwrap();
        assert_eq!(bytes, apng.len() as u64);

        let mut reader = png::Decoder::new(&apng[..]).read_info().unwrap();
        let actl = reader.info().animation_control.unwrap();
        assert_eq!((actl.num_frames, actl.num_plays), (3, 0));
        assert_eq!((reader.info().width, reader.info().height), (4, 3));
        let mut seen = Vec::new();
        let mut buf = vec![0; reader.output_buffer_size()];
        for _ in 0..3 {
            let out = reader.next_frame(&mut buf).unwrap();
            let fc = reader.info().frame_control.unwrap();
            seen.push((fc.x_offset, fc.y_offset, fc.width, fc.height, fc.delay_num, fc.delay_den, buf[..3].to_vec()));
            assert_eq!((out.width, out.height), (fc.width, fc.height));
        }
        assert_eq!(seen[0], (0, 0, 4, 3, 125, 1000, vec![255, 0, 0]));
        assert_eq!(seen[1], (1, 1, 2, 2, 1125, 1000, vec![0, 255, 0]));
        assert_eq!(seen[2], (3, 0, 1, 1, 750, 1000, vec![0, 0, 255]));
    }

    #[test]
    fn bad_frames_are_refused() {
        let mut w = Writer::new(Vec::new(), 4, 3, 2);
        assert!(w.frame(&entry(0, (0, 0, 2, 2), false), &solid(2, 2, [0; 3]), 100).is_err(), "first a whole frame");
        w.frame(&entry(0, (0, 0, 4, 3), true), &solid(4, 3, [0; 3]), 100).unwrap();
        assert!(w.frame(&entry(1, (3, 2, 2, 2), false), &solid(2, 2, [0; 3]), 100).is_err(), "off the picture");
        assert!(w.frame(&entry(1, (0, 0, 2, 2), false), &solid(1, 1, [0; 3]), 100).is_err(), "not the size of the index");
        assert!(parse(b"GIF89a").is_err());
        assert!(w.finish().is_err(), "a frame missing");
    }

    #[test]
    fn a_folder_is_assembled_unless_too_large() {
        let dir = std::env::temp_dir().join(format!("nova-record-apng-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let entries = vec![entry(0, (0, 0, 8, 6), true), entry(200, (2, 2, 3, 3), false), entry(400, (0, 0, 6, 4), true)];
        std::fs::write(dir.join(&entries[0].file), solid(8, 6, [9, 9, 9])).unwrap();
        std::fs::write(dir.join(&entries[1].file), solid(3, 3, [200, 9, 9])).unwrap();
        std::fs::write(dir.join(&entries[2].file), solid(6, 4, [9, 9, 200])).unwrap();
        let out = dir.join("session.apng");
        let made = assemble(&dir, &entries, 1000, &out, 1 << 20).unwrap();
        assert!(matches!(made, Assembled::Written { frames: 2, .. }), "the key frame of another size and what follows are left out: {made:?}");
        let reader = png::Decoder::new(File::open(&out).unwrap()).read_info().unwrap();
        assert_eq!(reader.info().animation_control.unwrap().num_frames, 2);
        std::fs::remove_file(&out).unwrap();
        assert!(matches!(assemble(&dir, &entries, 1000, &out, 10).unwrap(), Assembled::TooLarge { .. }));
        assert!(!out.exists() && !out.with_extension("apng.part").exists());
        assert_eq!(assemble(&dir, &[], 0, &out, 10).unwrap(), Assembled::Empty);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
