// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! У3d: the
//! Mac decodes a region's H.264 stream with VideoToolbox.
//!
//! The contract these tests fix (the names are theirs, the implementation
//! follows them):
//!
//! - `crate::h264::VideoToolbox` (`src/h264.rs`, only on macOS), made by
//!   `VideoToolbox::new()`, is a `nova_remote_tiles::FrameDecoder` and `Send`
//!   (it lives in a window's task in `net.rs`, across its awaits).
//! - `start(sps, pps, width, height)`: the format from SPS/PPS
//!   (`CMVideoFormatDescriptionCreateFromH264ParameterSets`); the size it
//!   names (`CMVideoFormatDescriptionGetDimensions`) not `width` × `height`
//!   → `Err` before a session is made, and no session is left open (the
//!   frames after it are `Err` too). Otherwise a new session, output
//!   `kCVPixelFormatType_32BGRA`.
//! - `frame(data)` decodes synchronously (`EnableAsynchronousDecompression`
//!   and `EnableTemporalProcessing` both zero): the picture of *this* frame
//!   is what it returns, `width * height * 4` bytes of BGRA rows, opaque.
//!   No session, bytes that are not AVCC (a NAL longer than what is left),
//!   no picture, or a failed `OSStatus` → `Err` with text, never a panic.
//!
//! These tests are wired from `lib.rs` (`h264_tests`, macOS only), so
//! `src/h264.rs` does not declare them. Fixtures: `testdata/*.h264s`, made
//! by `testdata/make-h264.py` (ffmpeg's libx264 set as openh264 is in У3b,
//! with the VUI of BT.601 limited range); each picture is the formula below.

use crate::h264::VideoToolbox;
use nova_remote_tiles::{ApplyError, Canvas, FrameDecoder, Rect, Tile};

pub(crate) const PATCHES_640: &[u8] = include_bytes!("../../testdata/patches-640x360.h264s");
pub(crate) const PATCHES_1280: &[u8] = include_bytes!("../../testdata/patches-1280x720.h264s");
const MOTION: &[u8] = include_bytes!("../../testdata/motion-320x180.h264s");
const MOTION_SIZE: (u32, u32) = (320, 180);

/// How far the middle of a patch may be from its source, per channel: BT.601
/// limited range both ways (a wrong matrix moves saturated colours by tens,
/// a wrong range moves black and white by 16).
const PATCH_NEAR: u8 = 3;
/// The least PSNR of a decoded frame to its source (the stream is at qp 20).
const MIN_PSNR: f64 = 30.0;

/// A fixture as the server sends it: SPS, PPS, each frame in AVCC.
pub(crate) struct Stream {
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
    pub frames: Vec<Vec<u8>>,
}

/// `bytes` as its records: a 4-byte big-endian length, then that many bytes.
pub(crate) fn stream(bytes: &[u8]) -> Stream {
    let mut records = vec![];
    let mut rest = bytes;
    while let Some((len, tail)) = rest.split_first_chunk::<4>() {
        let len = u32::from_be_bytes(*len) as usize;
        assert!(len <= tail.len(), "the harness: a record of {len} bytes, {} left", tail.len());
        records.push(tail[..len].to_vec());
        rest = &tail[len..];
    }
    assert!(rest.is_empty() && records.len() >= 3, "the harness: SPS, PPS and frames");
    let frames = records.split_off(2);
    let pps = records.pop().unwrap();
    let sps = records.pop().unwrap();
    assert_eq!((sps[0] & 0x1F, pps[0] & 0x1F), (7, 8), "the harness: SPS, then PPS");
    Stream { sps, pps, frames }
}

/// Frame `seq` of `s` as a tile of stream `id` in `rect`: the key carries SPS/PPS.
pub(crate) fn tile(s: &Stream, id: u32, seq: u32, rect: Rect) -> Tile {
    let key = seq == 0;
    let (sps, pps) = if key { (s.sps.clone(), s.pps.clone()) } else { (vec![], vec![]) };
    Tile::H264 { rect, stream: id, seq, sps, pps, data: s.frames[seq as usize].clone() }
}

/// BGRA of the patches left to right, black, white, red, green, blue; the
/// second frame has them the other way round.
const PATCHES: [(&str, [u8; 3]); 5] =
    [("black", [0, 0, 0]), ("white", [255, 255, 255]), ("red", [0, 0, 255]), ("green", [0, 255, 0]), ("blue", [255, 0, 0])];

/// Where the middle of each patch of frame `t` is, and what it is.
pub(crate) fn patch_middles(w: u32, h: u32, t: usize) -> Vec<(&'static str, u32, u32, [u8; 3])> {
    (0..5)
        .map(|k| {
            let (name, bgr) = if t == 0 { PATCHES[k] } else { PATCHES[4 - k] };
            (name, (2 * k as u32 + 1) * w / 10, h / 2, bgr)
        })
        .collect()
}

/// A triangle wave of period 512, 0..255.
fn tri(a: i64) -> u8 {
    ((a.rem_euclid(512) - 256).abs()).min(255) as u8
}

/// Frame `t` of the motion stream, as `make-h264.py` draws it.
fn motion(t: i64) -> Vec<u8> {
    let (w, h) = MOTION_SIZE;
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..i64::from(h) {
        for x in 0..i64::from(w) {
            out.extend([tri(2 * x + 2 * y - 24 * t), tri(4 * y + 16 * t), tri(4 * x + 32 * t), 255]);
        }
    }
    out
}

/// PSNR of the colour channels of two BGRA pictures, in dB.
fn psnr(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let (mut sum, mut n) = (0.0, 0.0);
    for (p, q) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        for c in 0..3 {
            let d = f64::from(p[c]) - f64::from(q[c]);
            sum += d * d;
            n += 1.0;
        }
    }
    if sum == 0.0 { 99.0 } else { 10.0 * (255.0 * 255.0 / (sum / n)).log10() }
}

fn opaque(bgra: &[u8]) -> bool {
    bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

/// The channels at (`x`, `y`) of a picture `w` wide.
fn at(bgra: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = (y as usize * w as usize + x as usize) * 4;
    bgra[i..i + 4].try_into().unwrap()
}

/// What differs by more than `PATCH_NEAR` in frame `t`'s patches of a `w` wide picture.
pub(crate) fn patches_off(bgra: &[u8], w: u32, h: u32, t: usize) -> Vec<String> {
    patch_middles(w, h, t)
        .into_iter()
        .filter_map(|(name, x, y, want)| {
            let got = at(bgra, w, x, y);
            let off = (0..3).any(|c| got[c].abs_diff(want[c]) > PATCH_NEAR) || got[3] != 255;
            off.then(|| format!("{name} at ({x}, {y}) is BGRA {got:?}, the source {want:?}"))
        })
        .collect()
}

#[test]
fn vt_decoder_lives_in_a_window_task() {
    fn send<T: Send + 'static>() {}
    send::<VideoToolbox>();
}

#[test]
fn vt_decodes_openh264_stream() {
    let s = stream(MOTION);
    assert_eq!(s.frames.len(), 30, "the harness: a key frame and 29 P");
    let (w, h) = MOTION_SIZE;
    let mut vt = VideoToolbox::new();
    vt.start(&s.sps, &s.pps, w, h).expect("a session for the key frame");
    for (t, data) in s.frames.iter().enumerate() {
        let bgra = vt.frame(data).unwrap_or_else(|e| panic!("frame {t} does not decode: {e}"));
        assert_eq!(bgra.len(), w as usize * h as usize * 4, "frame {t}: BGRA rows of the session's size");
        assert!(opaque(&bgra), "frame {t}: every pixel opaque, or the canvas would blend it");
        let db = psnr(&bgra, &motion(t as i64));
        assert!(db >= MIN_PSNR, "frame {t}: PSNR to the source {db:.1} dB, under {MIN_PSNR}");
    }
}

// What `frame` returns is this frame's picture, not the one before it: a
// decoder that hands pictures out later (asynchronous, or reordering) is
// one frame behind here, which the source shows (each frame moves 8–32
// pixels). If VideoToolbox does not deliver before `DecodeFrame` returns,
// the fix is `VTDecompressionSessionWaitForAsynchronousFrames` after each
// frame, not asynchrony.
#[test]
fn vt_output_arrives_before_return() {
    let s = stream(MOTION);
    let (w, h) = MOTION_SIZE;
    let mut vt = VideoToolbox::new();
    vt.start(&s.sps, &s.pps, w, h).expect("a session");
    for (t, data) in s.frames.iter().enumerate() {
        let bgra = vt.frame(data).unwrap_or_else(|e| panic!("frame {t}: {e}"));
        if t == 0 {
            continue;
        }
        let (now, before) = (motion(t as i64), motion(t as i64 - 1));
        assert!(psnr(&now, &before) < 25.0, "the harness: frame {t} differs from the one before it");
        let (to_now, to_before) = (psnr(&bgra, &now), psnr(&bgra, &before));
        assert!(
            to_now >= MIN_PSNR && to_now > to_before + 6.0,
            "frame {t}: what `frame` returned is {to_now:.1} dB to this frame and {to_before:.1} dB to the one before — it came late"
        );
    }
}

// The SPS's VUI says BT.601, limited range; VideoToolbox converts to BGRA
// by it. Without it the Mac picks the matrix by size (BT.709 from HD), so
// 1280×720 is the one that shows it. One decoder for both streams: each
// key frame is a new session, of its own size.
#[test]
fn vt_color_patches_match() {
    let mut vt = VideoToolbox::new();
    for (bytes, w, h) in [(PATCHES_1280, 1280, 720), (PATCHES_640, 640, 360), (PATCHES_1280, 1280, 720)] {
        let s = stream(bytes);
        vt.start(&s.sps, &s.pps, w, h).unwrap_or_else(|e| panic!("{w}x{h}: no session: {e}"));
        for (t, data) in s.frames.iter().enumerate() {
            let bgra = vt.frame(data).unwrap_or_else(|e| panic!("{w}x{h} frame {t}: {e}"));
            assert_eq!(bgra.len(), w as usize * h as usize * 4, "{w}x{h} frame {t}");
            let off = patches_off(&bgra, w, h, t);
            assert!(off.is_empty(), "{w}x{h} frame {t}: more than ±{PATCH_NEAR} off (matrix or range): {off:#?}");
        }
    }
}

#[test]
fn vt_key_with_other_size_refused() {
    let s = stream(PATCHES_640);
    let mut vt = VideoToolbox::new();
    for (w, h) in [(1280, 720), (320, 180), (640, 368)] {
        let err = vt.start(&s.sps, &s.pps, w, h).expect_err(&format!("an SPS of 640x360 for a {w}x{h} tile is refused"));
        assert!(!err.is_empty(), "the reason is told");
        assert!(vt.frame(&s.frames[0]).is_err(), "no session is left after a refused key ({w}x{h})");
    }
    vt.start(&s.sps, &s.pps, 640, 360).expect("the same decoder opens a session of the right size after");
    let bgra = vt.frame(&s.frames[0]).expect("and decodes in it");
    assert_eq!(patches_off(&bgra, 640, 360, 0), Vec::<String>::new());

    // Through the canvas: an error that asks for the window again, and
    // the pixels are not touched.
    let mut canvas = Canvas::new(1280, 720);
    let before = canvas.clone();
    let err = canvas.apply_with(&tile(&s, 1, 0, Rect::new(0, 0, 1280, 720)), &mut vt).expect_err("refused");
    assert!(matches!(err, ApplyError::H264 { .. }) && err.asks_resend(), "{err:?}");
    assert_eq!(canvas.pixels, before.pixels, "nothing drawn from a refused key");
}

#[test]
fn vt_garbage_is_an_error_not_a_panic() {
    let s = stream(PATCHES_640);
    let mut vt = VideoToolbox::new();
    assert!(vt.frame(&s.frames[0]).is_err(), "a frame with no session");
    let cut_sps = &s.sps[..3];
    for (what, sps, pps) in [("a cut SPS", cut_sps, &s.pps[..]), ("PPS for SPS", &s.pps[..], &s.sps[..]), ("noise", &[0x13; 16][..], &[0x13; 8][..])] {
        let err = vt.start(sps, pps, 640, 360).expect_err(&format!("{what} opens no session"));
        assert!(!err.is_empty(), "{what}: the reason is told");
    }
    vt.start(&s.sps, &s.pps, 640, 360).expect("a session");
    let mut longer = s.frames[0].clone();
    let all = longer.len() as u32;
    longer[..4].copy_from_slice(&all.to_be_bytes());
    let not_avcc: [(&str, Vec<u8>); 4] = [
        ("no bytes", vec![]),
        ("a NAL longer than what is left", longer),
        ("a length and no NAL", vec![0, 0, 0, 0]),
        ("three bytes", vec![0, 0, 1]),
    ];
    for (what, data) in not_avcc {
        let err = vt.frame(&data).expect_err(&format!("{what}: no picture"));
        assert!(!err.is_empty(), "{what}: the reason is told");
    }
    // Noise that is AVCC: VideoToolbox may refuse it or conceal it, but
    // never panics, and a picture is of the session's size.
    let noise: Vec<u8> = [0, 0, 0, 60, 0x41].into_iter().chain((0..59).map(|i| (i * 37 + 11) as u8)).collect();
    if let Ok(bgra) = vt.frame(&noise) {
        assert_eq!(bgra.len(), 640 * 360 * 4);
    }
}

// A frame VideoToolbox refuses breaks the stream: one `Resend`, then its
// frames are thrown away with none; a key of a stream above it draws again.
#[test]
fn vt_bad_frame_asks_resend_once() {
    let s = stream(PATCHES_640);
    let rect = Rect::new(0, 0, 640, 360);
    let mut vt = VideoToolbox::new();
    let mut canvas = Canvas::new(640, 360);
    canvas.apply_with(&tile(&s, 1, 0, rect), &mut vt).expect("the key frame draws");
    assert_eq!(patches_off(&canvas.pixels, 640, 360, 0), Vec::<String>::new(), "the key's patches on the canvas");
    let drawn = canvas.pixels.clone();

    let mut bad = tile(&s, 1, 1, rect);
    if let Tile::H264 { data, .. } = &mut bad {
        data.truncate(4 + 2);
        data[..4].copy_from_slice(&64u32.to_be_bytes());
    }
    let err = canvas.apply_with(&bad, &mut vt).expect_err("a frame that is not AVCC");
    assert!(matches!(err, ApplyError::H264 { .. }) && err.asks_resend(), "the first error asks for the window again: {err:?}");

    let after = canvas.apply_with(&tile(&s, 1, 1, rect), &mut vt);
    assert!(after.as_ref().map_or_else(|e| !e.asks_resend(), |()| true), "the broken stream's next frame asks nothing: {after:?}");
    assert_eq!(canvas.pixels, drawn, "nor is it drawn");

    canvas.apply_with(&tile(&s, 2, 0, rect), &mut vt).expect("a key of a stream above draws again");
    canvas.apply_with(&tile(&s, 2, 1, rect), &mut vt).expect("and its next frame");
    assert_eq!(patches_off(&canvas.pixels, 640, 360, 1), Vec::<String>::new(), "the second frame's patches (reversed)");
}

// The first session of a process takes seconds; after `warm` one opens at once.
#[test]
fn vt_session_after_warm_opens_fast() {
    crate::h264::warm();
    let s = stream(PATCHES_640);
    let mut vt = VideoToolbox::new();
    let started = std::time::Instant::now();
    vt.start(&s.sps, &s.pps, 640, 360).expect("a session on the fixture");
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_millis(500), "a session after warm took {took:?}");
}
