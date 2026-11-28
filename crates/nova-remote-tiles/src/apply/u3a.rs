// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! У3a:
//! a region's H.264 stream on the client.
//!
//! The contract these tests fix (the names are theirs, the implementation
//! follows them):
//!
//! - `crate::FrameDecoder` (re-exported at the crate root):
//!   `start(&mut self, sps: &[u8], pps: &[u8], width: u32, height: u32) -> Result<(), String>`
//!   opens a new session for a key frame of `width` × `height` (the tile's
//!   rect); `frame(&mut self, data: &[u8]) -> Result<Vec<u8>, String>` decodes
//!   one frame (`data`: its NAL units in AVCC, no SPS/PPS) into BGRA rows of
//!   that size, `width * height * 4` bytes. A key frame is `start` and then
//!   `frame` of its `data`. Errors are text.
//! - `Canvas::apply_with(&mut self, &Tile, &mut dyn FrameDecoder)` next to
//!   `apply`; the canvas copies the rows into `rect` (checking their length
//!   first) and keeps the decoder nowhere. `Canvas::apply` without a
//!   decoder refuses `Tile::H264` with `ApplyError::H264`, which asks for
//!   the window again (`asks_resend`).
//! - `Canvas::stream: Option<crate::StreamState>`, `StreamState { id, seq,
//!   rect, broken }`: the stream the canvas follows, cloned and compared with
//!   the rest of the canvas.
//! - Thrown away without `Resend`: a key frame of a stream not above the
//!   current one is `Err` with `asks_resend() == false` and names both
//!   streams (the caller warns with it); a frame of a broken stream is
//!   `Ok(())` or such an `Err` (the caller counts it at debug), never a
//!   second `Resend`.
//!
//! `h264-test`: `crate::h264::OpenH264` (`OpenH264::new()`), a
//! `FrameDecoder` on openh264 for these tests, the stand of У3c and the
//! probe; it checks the size its SPS names against the tile's.

use super::*;
use crate::FrameDecoder;

/// SPS/PPS a fake key frame carries: not empty, so the tile is a key.
const SPS: &[u8] = &[0x67, 0x42, 0xC0, 0x1E];
const PPS: &[u8] = &[0x68, 0xCE, 0x3C, 0x80];

/// A decoder that records what it is given and paints each frame one
/// grey: the value of its data's first byte.
#[derive(Default)]
struct Fake {
    starts: Vec<(Vec<u8>, Vec<u8>, u32, u32)>,
    frames: Vec<Vec<u8>>,
    size: (u32, u32),
    fail_start: Option<String>,
    fail_frame: Option<String>,
    /// Bytes to give instead of `width * height * 4` (a broken decoder).
    wrong_len: Option<usize>,
}

impl FrameDecoder for Fake {
    fn start(&mut self, sps: &[u8], pps: &[u8], width: u32, height: u32) -> Result<(), String> {
        self.starts.push((sps.to_vec(), pps.to_vec(), width, height));
        if let Some(e) = &self.fail_start {
            return Err(e.clone());
        }
        self.size = (width, height);
        Ok(())
    }

    fn frame(&mut self, data: &[u8]) -> Result<Vec<u8>, String> {
        self.frames.push(data.to_vec());
        if let Some(e) = &self.fail_frame {
            return Err(e.clone());
        }
        let grey = data.first().copied().unwrap_or(0);
        let len = self.wrong_len.unwrap_or(self.size.0 as usize * self.size.1 as usize * 4);
        Ok([grey, grey, grey, 255].into_iter().cycle().take(len).collect())
    }
}

fn key(stream: u32, rect: Rect, grey: u8) -> Tile {
    Tile::H264 { rect, stream, seq: 0, sps: SPS.to_vec(), pps: PPS.to_vec(), data: vec![grey, 0x65, 0x88] }
}

fn p(stream: u32, seq: u32, rect: Rect, grey: u8) -> Tile {
    Tile::H264 { rect, stream, seq, sps: vec![], pps: vec![], data: vec![grey, 0x41, 0x9A] }
}

/// A canvas whose every byte is 7: what a frame did not touch stays 7.
fn sevens(width: u32, height: u32) -> Canvas {
    let mut canvas = Canvas::new(width, height);
    canvas.pixels.fill(7);
    canvas
}

fn pixel(canvas: &Canvas, x: u32, y: u32) -> [u8; 4] {
    let at = (y as usize * canvas.width as usize + x as usize) * 4;
    canvas.pixels[at..at + 4].try_into().unwrap()
}

/// Every pixel of `canvas` is `inside` in `rect` and 7 outside it.
fn painted(canvas: &Canvas, rect: Rect, inside: [u8; 4]) -> bool {
    (0..canvas.height).all(|y| {
        (0..canvas.width).all(|x| {
            let within = (rect.x..rect.x + rect.w).contains(&x) && (rect.y..rect.y + rect.h).contains(&y);
            pixel(canvas, x, y) == if within { inside } else { [7; 4] }
        })
    })
}

fn is_h264(err: &ApplyError) -> bool {
    matches!(err, ApplyError::H264 { .. })
}

/// The tile asked for the window again: an H.264 error with `asks_resend`.
#[track_caller]
fn asks_resend(result: Result<(), ApplyError>, what: &str) -> ApplyError {
    let err = result.expect_err(what);
    assert!(is_h264(&err), "{what}: an H.264 error, got {err:?}");
    assert!(err.asks_resend(), "{what}: asks for the window again (Resend), got {err:?}");
    err
}

/// The tile was thrown away without a `Resend`.
#[track_caller]
fn quietly_dropped(result: Result<(), ApplyError>, what: &str) {
    if let Err(err) = result {
        assert!(!err.asks_resend(), "{what}: thrown away without a second Resend, got {err:?}");
    }
}

const RECT: Rect = Rect { x: 16, y: 8, w: 64, h: 48 };

fn state(canvas: &Canvas) -> (u32, u32, Rect, bool) {
    let s = canvas.stream.as_ref().expect("the canvas follows a stream");
    (s.id, s.seq, s.rect, s.broken)
}

#[test]
fn h264_frames_are_drawn_into_their_rect() {
    let mut canvas = sevens(128, 96);
    let mut dec = Fake::default();
    canvas.apply_with(&key(3, RECT, 40), &mut dec).expect("a key frame of a new stream is taken");
    assert_eq!(dec.starts, [(SPS.to_vec(), PPS.to_vec(), RECT.w, RECT.h)], "a key frame opens a session from its SPS/PPS, of the tile's size");
    assert_eq!(dec.frames, [vec![40, 0x65, 0x88]], "and its data is decoded");
    assert!(painted(&canvas, RECT, [40, 40, 40, 255]), "the rows go into the rect, nothing outside it changes");
    assert_eq!(state(&canvas), (3, 0, RECT, false));

    canvas.apply_with(&p(3, 1, RECT, 90), &mut dec).expect("the next frame of the stream");
    assert_eq!(dec.starts.len(), 1, "a frame that is not a key opens no session");
    assert_eq!(dec.frames.len(), 2);
    assert!(painted(&canvas, RECT, [90, 90, 90, 255]));
    assert_eq!(state(&canvas), (3, 1, RECT, false), "seq moves on");
}

#[test]
fn h264_without_decoder_asks_resend() {
    // The calls of `apply` before У3 (nova-remote-app, nova-remoted) still
    // build; a frame they cannot decode asks for the window again whole.
    for tile in [key(1, RECT, 40), p(1, 1, RECT, 40)] {
        let mut canvas = sevens(128, 96);
        let before = canvas.clone();
        let err = asks_resend(canvas.apply(&tile), "an H.264 tile without a decoder");
        assert_eq!(canvas, before, "the canvas is unchanged");
        assert!(err.to_string().contains(&format!("{RECT:?}")), "the warning names the tile: {err}");
    }
}

#[test]
fn p_without_key_asks_resend() {
    let mut canvas = sevens(128, 96);
    let before = canvas.clone();
    let mut dec = Fake::default();
    let err = asks_resend(canvas.apply_with(&p(1, 1, RECT, 40), &mut dec), "a frame with no key before it");
    assert!(err.to_string().contains(&format!("{RECT:?}")), "the warning names the tile: {err}");
    assert!(dec.frames.is_empty() && dec.starts.is_empty(), "the decoder never sees a frame out of its chain");
    assert_eq!(canvas.pixels, before.pixels);
    // The chain is broken: the frames still in flight do not ask again.
    for seq in 2..5 {
        quietly_dropped(canvas.apply_with(&p(1, seq, RECT, 40), &mut dec), "the next frames of the broken stream");
    }
    assert!(dec.frames.is_empty());
    assert_eq!(canvas.pixels, before.pixels);
    canvas.apply_with(&key(2, RECT, 60), &mut dec).expect("a key of a new stream starts again");
    assert!(painted(&canvas, RECT, [60, 60, 60, 255]));
}

#[test]
fn seq_gap_asks_resend() {
    let mut canvas = sevens(128, 96);
    let mut dec = Fake::default();
    canvas.apply_with(&key(1, RECT, 40), &mut dec).unwrap();
    let before = canvas.pixels.clone();
    let err = asks_resend(canvas.apply_with(&p(1, 2, RECT, 90), &mut dec), "seq 2 after 0");
    assert!(err.to_string().contains('2'), "the warning says what came: {err}");
    assert_eq!(dec.frames.len(), 1, "the decoder does not get a frame out of its chain");
    assert_eq!(canvas.pixels, before, "the canvas is unchanged");
    let (id, seq, _, broken) = state(&canvas);
    assert_eq!((id, seq, broken), (1, 0, true), "the stream is broken, seq stays");
    // A repeat of a seq is a break too, on a fresh stream.
    let mut canvas = sevens(128, 96);
    canvas.apply_with(&key(1, RECT, 40), &mut dec).unwrap();
    canvas.apply_with(&p(1, 1, RECT, 50), &mut dec).unwrap();
    asks_resend(canvas.apply_with(&p(1, 1, RECT, 60), &mut dec), "seq 1 again");
    assert!(painted(&canvas, RECT, [50, 50, 50, 255]));
}

#[test]
fn other_stream_p_asks_resend() {
    for other in [0, 2, 9] {
        let mut canvas = sevens(128, 96);
        let mut dec = Fake::default();
        canvas.apply_with(&key(1, RECT, 40), &mut dec).unwrap();
        let before = canvas.pixels.clone();
        asks_resend(canvas.apply_with(&p(other, 1, RECT, 90), &mut dec), &format!("a frame of stream {other} while 1 is open"));
        assert_eq!(dec.frames.len(), 1, "stream {other}: the decoder does not get it");
        assert_eq!(canvas.pixels, before, "stream {other}: the canvas is unchanged");
    }
}

#[test]
fn p_with_other_rect_asks_resend() {
    let others = [
        Rect::new(RECT.x + 2, RECT.y, RECT.w, RECT.h),
        Rect::new(RECT.x, RECT.y, RECT.w - 2, RECT.h),
        Rect::new(RECT.x, RECT.y + 2, RECT.w, RECT.h + 2),
    ];
    for other in others {
        let mut canvas = sevens(128, 96);
        let mut dec = Fake::default();
        canvas.apply_with(&key(1, RECT, 40), &mut dec).unwrap();
        let before = canvas.pixels.clone();
        asks_resend(canvas.apply_with(&p(1, 1, other, 90), &mut dec), &format!("a frame of {other:?} in a stream of {RECT:?}"));
        assert_eq!(dec.frames.len(), 1, "{other:?}: the decoder does not get it");
        assert_eq!(canvas.pixels, before, "{other:?}: the canvas is unchanged");
        assert!(state(&canvas).3, "{other:?}: the stream is broken");
    }
}

#[test]
fn broken_stream_asks_resend_once() {
    // The key frame is refused (no session); 6 frames of the stream are
    // already in flight (RTT 80 ms): one Resend, not seven.
    let mut canvas = sevens(128, 96);
    let before = canvas.pixels.clone();
    let mut dec = Fake { fail_start: Some("no session: boom-17".into()), ..Fake::default() };
    let mut results = vec![canvas.apply_with(&key(4, RECT, 40), &mut dec)];
    let first = results[0].as_ref().expect_err("a key the decoder refuses");
    assert!(first.to_string().contains("boom-17"), "the decoder's text is in the error: {first}");
    assert!(first.to_string().contains(&format!("{RECT:?}")), "and the tile: {first}");
    let after_key = canvas.stream.clone();
    for seq in 1..=6 {
        results.push(canvas.apply_with(&p(4, seq, RECT, 90), &mut dec));
    }
    let resends = results.iter().filter(|r| r.as_ref().is_err_and(ApplyError::asks_resend)).count();
    assert_eq!(resends, 1, "exactly one Resend for the stream: {results:?}");
    assert!(results[0].as_ref().is_err_and(ApplyError::asks_resend), "and it is the first error's");
    assert!(dec.frames.is_empty(), "frames of a broken stream never reach the decoder");
    assert_eq!(canvas.stream, after_key, "seq does not move");
    let (id, _, _, broken) = state(&canvas);
    assert_eq!((id, broken), (4, true));
    assert_eq!(canvas.pixels, before, "the canvas is unchanged");

    // The same when the decoder fails on a frame in the middle.
    let mut canvas = sevens(128, 96);
    let mut dec = Fake::default();
    canvas.apply_with(&key(4, RECT, 40), &mut dec).unwrap();
    canvas.apply_with(&p(4, 1, RECT, 50), &mut dec).unwrap();
    dec.fail_frame = Some("bad slice".into());
    let mut results = vec![canvas.apply_with(&p(4, 2, RECT, 60), &mut dec)];
    dec.fail_frame = None;
    for seq in 3..=8 {
        results.push(canvas.apply_with(&p(4, seq, RECT, 70), &mut dec));
    }
    assert_eq!(results.iter().filter(|r| r.as_ref().is_err_and(ApplyError::asks_resend)).count(), 1, "{results:?}");
    assert_eq!(dec.frames.len(), 3, "after the failed frame the decoder gets none of the stream");
    assert_eq!(state(&canvas), (4, 1, RECT, true), "seq stays at the last frame taken");
    assert!(painted(&canvas, RECT, [50, 50, 50, 255]), "the canvas keeps the last good frame");
}

#[test]
fn broken_stream_heals_on_next_key() {
    let mut canvas = sevens(128, 96);
    let mut dec = Fake { fail_start: Some("no session".into()), ..Fake::default() };
    asks_resend(canvas.apply_with(&key(4, RECT, 40), &mut dec), "a refused key");
    dec.fail_start = None;
    // Not above the broken one: still thrown away, no second Resend.
    for stream in [3, 4] {
        quietly_dropped(canvas.apply_with(&key(stream, RECT, 50), &mut dec), &format!("a key of stream {stream}"));
        assert!(state(&canvas).3, "a key of stream {stream} does not heal stream 4");
    }
    assert_eq!(dec.starts.len(), 1, "no session for those keys");
    canvas.apply_with(&key(5, RECT, 60), &mut dec).expect("a key of a stream above every one seen heals");
    assert_eq!(state(&canvas), (5, 0, RECT, false));
    assert!(painted(&canvas, RECT, [60, 60, 60, 255]));
    canvas.apply_with(&p(5, 1, RECT, 70), &mut dec).expect("and its frames follow");
    assert!(painted(&canvas, RECT, [70, 70, 70, 255]));
}

#[test]
fn stale_key_of_old_stream_dropped_without_resend() {
    let mut canvas = sevens(128, 96);
    let mut dec = Fake::default();
    canvas.apply_with(&key(57, RECT, 40), &mut dec).unwrap();
    canvas.apply_with(&p(57, 1, RECT, 50), &mut dec).unwrap();
    let before = canvas.clone();
    for stale in [41, 57] {
        let err = canvas.apply_with(&key(stale, RECT, 90), &mut dec).expect_err("a late key of a stream not above the current one");
        assert!(!err.asks_resend(), "stream {stale}: thrown away without a Resend, got {err:?}");
        let said = err.to_string();
        assert!(said.contains(&stale.to_string()) && said.contains("57"), "stream {stale}: the warning names the current and the late stream: {said:?}");
        assert_eq!(canvas, before, "stream {stale}: canvas and stream unchanged");
    }
    assert_eq!((dec.starts.len(), dec.frames.len()), (1, 2), "the decoder is not touched");
    canvas.apply_with(&p(57, 2, RECT, 60), &mut dec).expect("the current stream goes on");
    assert_eq!(state(&canvas), (57, 2, RECT, false));
}

#[test]
fn decoder_output_of_wrong_size_asks_resend() {
    let mut canvas = sevens(128, 96);
    let before = canvas.pixels.clone();
    let mut dec = Fake { wrong_len: Some(RECT.w as usize * RECT.h as usize * 4 - 4), ..Fake::default() };
    asks_resend(canvas.apply_with(&key(1, RECT, 40), &mut dec), "a decoder that gives fewer bytes than the rect");
    assert_eq!(canvas.pixels, before, "nothing is written");
}

#[test]
fn h264_tile_outside_the_buffer_is_refused() {
    let mut canvas = sevens(64, 48);
    let before = canvas.clone();
    let mut dec = Fake::default();
    let rect = Rect::new(2, 0, 64, 48);
    assert!(canvas.apply_with(&key(1, rect, 40), &mut dec).is_err());
    assert_eq!(canvas, before);
    assert!(dec.starts.is_empty() && dec.frames.is_empty(), "the decoder sees no frame outside the buffer");
}

#[test]
fn new_canvas_has_no_stream() {
    assert_eq!(Canvas::new(64, 48).stream, None);
    // After `Size` the canvas is made anew; the decoder next to it stays.
    let mut dec = Fake::default();
    let mut canvas = sevens(128, 96);
    canvas.apply_with(&key(1, RECT, 40), &mut dec).unwrap();
    let mut canvas = sevens(160, 120);
    assert_eq!(canvas.stream, None);
    asks_resend(canvas.apply_with(&p(1, 1, RECT, 50), &mut dec), "a frame of the old canvas's stream");
    canvas.apply_with(&key(2, RECT, 60), &mut dec).expect("the same decoder takes the next stream");
    assert!(painted(&canvas, RECT, [60, 60, 60, 255]));
}

#[test]
fn canvas_still_clone_and_eq() {
    fn clone_and_eq<T: Clone + PartialEq + Eq + std::fmt::Debug>() {}
    clone_and_eq::<Canvas>();
    let mut dec = Fake::default();
    let mut canvas = sevens(128, 96);
    canvas.apply_with(&key(1, RECT, 40), &mut dec).unwrap();
    let copy = canvas.clone();
    assert_eq!(copy, canvas, "a clone keeps the pixels and the stream");
    assert_eq!(copy.stream, canvas.stream);
    canvas.apply_with(&p(1, 1, RECT, 40), &mut dec).unwrap();
    assert_eq!(canvas.pixels, copy.pixels, "the same grey: the pixels are equal");
    assert_ne!(canvas, copy, "but the stream moved on, and the canvases differ");
}

/// The fixture through openh264: `testdata/red-blue-64x48.h264`, Annex B,
/// Constrained Baseline, BT.601 limited range, made by
/// `ffmpeg -f rawvideo -pix_fmt bgra -s 64x48 -i … -c:v libx264 -profile:v baseline
/// -pix_fmt yuv420p -bf 0 -g 1000 -keyint_min 1000 -qp 10 -colorspace bt470bg
/// -color_range tv -x264-params scenecut=0:aud=0 -f h264`: frame 0 (IDR)
/// has the left 32 columns red and the right 32 blue, frame 1 (P) the two
/// swapped.
#[cfg(feature = "h264-test")]
mod openh264 {
    use super::*;
    use crate::h264::OpenH264;

    const RED_BLUE: &[u8] = include_bytes!("../../testdata/red-blue-64x48.h264");
    /// How far a decoded channel may be from the source (4:2:0 at qp 10).
    const NEAR: u8 = 16;

    /// SPS, PPS and the frames (each its slice NALs in AVCC: 4-byte length
    /// ahead), as the server sends them. SEI is left out.
    fn split(annex_b: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<Vec<u8>>) {
        let mut starts = vec![];
        let mut i = 0;
        while i + 3 <= annex_b.len() {
            if annex_b[i..i + 3] == [0, 0, 1] {
                starts.push(i + 3);
                i += 3;
            } else {
                i += 1;
            }
        }
        let (mut sps, mut pps, mut frames) = (vec![], vec![], vec![]);
        for (n, &s) in starts.iter().enumerate() {
            let mut end = starts.get(n + 1).map_or(annex_b.len(), |&next| next - 3);
            while end > s && annex_b[end - 1] == 0 {
                end -= 1;
            }
            let nal = &annex_b[s..end];
            match nal[0] & 0x1F {
                7 => sps = nal.to_vec(),
                8 => pps = nal.to_vec(),
                1 | 5 => {
                    let mut avcc = (nal.len() as u32).to_be_bytes().to_vec();
                    avcc.extend_from_slice(nal);
                    frames.push(avcc);
                }
                _ => {}
            }
        }
        assert!(!sps.is_empty() && !pps.is_empty() && frames.len() == 2, "the fixture is SPS, PPS, IDR, P");
        (sps, pps, frames)
    }

    fn near(got: [u8; 4], want: [u8; 4]) -> bool {
        got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= NEAR)
    }

    /// Left half `left`, right half `right` inside `rect` (2 columns either
    /// side of the middle not looked at), 7 outside.
    fn halves(canvas: &Canvas, rect: Rect, left: [u8; 4], right: [u8; 4]) {
        for y in 0..canvas.height {
            for x in 0..canvas.width {
                let got = pixel(canvas, x, y);
                let inside = (rect.x..rect.x + rect.w).contains(&x) && (rect.y..rect.y + rect.h).contains(&y);
                if !inside {
                    assert_eq!(got, [7; 4], "({x}, {y}) is outside the frame and stays as it was");
                    continue;
                }
                let dx = x - rect.x;
                if (rect.w / 2 - 2..rect.w / 2 + 2).contains(&dx) {
                    continue;
                }
                let want = if dx < rect.w / 2 { left } else { right };
                assert_eq!(got[3], 255, "({x}, {y}): opaque");
                assert!(near(got, want), "({x}, {y}): BGRA {got:?}, want about {want:?} (±{NEAR}); red and blue swapped is RGB in a BGRA canvas");
            }
        }
    }

    const RED: [u8; 4] = [0, 0, 255, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];

    #[test]
    fn h264_key_then_p_into_canvas() {
        let (sps, pps, frames) = split(RED_BLUE);
        let rect = Rect::new(64, 32, 64, 48);
        let mut canvas = sevens(192, 128);
        let mut dec = OpenH264::new();
        let key = Tile::H264 { rect, stream: 3, seq: 0, sps, pps, data: frames[0].clone() };
        canvas.apply_with(&key, &mut dec).expect("openh264 decodes the key frame into the canvas");
        halves(&canvas, rect, RED, BLUE);
        assert_eq!(state(&canvas), (3, 0, rect, false));
        let p = Tile::H264 { rect, stream: 3, seq: 1, sps: vec![], pps: vec![], data: frames[1].clone() };
        canvas.apply_with(&p, &mut dec).expect("and the P frame after it");
        halves(&canvas, rect, BLUE, RED);
        assert_eq!(state(&canvas), (3, 1, rect, false));
    }

    #[test]
    fn key_with_other_size_refused() {
        let (sps, pps, frames) = split(RED_BLUE);
        // The SPS names 64 × 48; the tile says otherwise.
        for rect in [Rect::new(0, 0, 64, 64), Rect::new(0, 0, 48, 64), Rect::new(0, 0, 128, 96), Rect::new(0, 0, 32, 48)] {
            let mut canvas = sevens(128, 96);
            let before = canvas.pixels.clone();
            let mut dec = OpenH264::new();
            let key = Tile::H264 { rect, stream: 1, seq: 0, sps: sps.clone(), pps: pps.clone(), data: frames[0].clone() };
            let err = asks_resend(canvas.apply_with(&key, &mut dec), &format!("an SPS of 64x48 in a tile of {rect:?}"));
            assert!(err.to_string().contains(&format!("{rect:?}")), "the warning names the tile: {err}");
            assert_eq!(canvas.pixels, before, "{rect:?}: nothing is written");
            // The right size in a new stream decodes on the same decoder.
            let good = Rect::new(0, 0, 64, 48);
            let key = Tile::H264 { rect: good, stream: 2, seq: 0, sps: sps.clone(), pps: pps.clone(), data: frames[0].clone() };
            canvas.apply_with(&key, &mut dec).expect("a key of the right size in the next stream");
            halves(&canvas, good, RED, BLUE);
        }
    }
}
