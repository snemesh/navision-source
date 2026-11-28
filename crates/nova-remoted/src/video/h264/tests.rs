// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! У3b: the H.264 encoder of a video region and the pure
//! part of its stream.
//!
//! Wiring: `pub mod h264;` in `video/mod.rs`, `#[cfg(test)] mod tests;` at
//! the end of `video/h264.rs`, `openh264 = "0.9.9"` (feature `source`, the
//! default) in `nova-remoted/Cargo.toml`. Run:
//! `cargo test -p nova-remoted video::h264 --locked`.
//!
//! The API these tests are written against (`super` = `video::h264`):
//!
//! - `pub fn bitrate(rect: Rect) -> u32` — the constant bitrate of a
//!   region, bits per second: 0.1 bit a pixel × w × h × 30.
//! - `pub fn even(rect: Rect) -> Rect` — the even rectangle inside `rect`:
//!   `x' = x + x mod 2`, `w' = (x + w − x')` down to even (0 if it would be
//!   negative), the same for `y`, `h`; never panics.
//! - `pub fn fits(rect: Rect) -> bool` — whether a region of this size
//!   goes as H.264: both sides ≥ 64, the larger side ≤ 3840 and the smaller
//!   ≤ 2160 (the limit of openh264 0.9.9, `Encoder max resolution 3840x2160
//!   horizontal or 2160x3840 vertical`).
//! - `#[derive(Default)] pub struct Stream` — number and frame of a
//!   window's stream, no codec in it:
//!   - `pub fn next(&mut self, rect: Rect, generation: u64, streams: &mut u32) -> Frame`
//!     — the frame the commit of detector rectangle `rect` on shared memory
//!     `generation` encodes. Its key is (`even(rect)`, `generation`); a key
//!     other than the open stream's, no stream yet or a stream marked
//!     closed → a new stream numbered from the connection's counter
//!     `streams` (which it advances), `seq` 0; otherwise the same stream,
//!     `seq` + 1.
//!   - `pub fn close(&mut self)` — the explicit «next frame is a new stream»
//!     (`Resend`, new `decodes`, a frame that did not go, scrolling, the
//!     region closed).
//! - `pub struct Frame { pub stream: u32, pub seq: u32, pub rect: Rect, pub new: bool }`
//!   — `rect` the even rectangle; `new`: first frame of a new stream, so a
//!   new encoder and a key frame.
//! - `pub struct Encoder` — openh264 for one stream:
//!   - `pub fn new(w: u32, h: u32) -> Result<Encoder, String>` — opened at
//!     once at `bitrate` of a `w`×`h` region, never changed.
//!   - `pub fn encode(&mut self, pixels: &[u8], stride: usize, rect: Rect, at: Duration) -> Result<Encoded, String>`
//!     — `rect` of the BGRA rows `pixels` (`stride` bytes from row to row),
//!     its size the encoder's, encoded with the time of its commit `at`
//!     (any fixed origin, the stream's first frame in these tests); an
//!     error (not a panic) for a rectangle not in the rows or of another
//!     size.
//! - `pub struct Encoded { pub sps: Vec<u8>, pub pps: Vec<u8>, pub data: Vec<u8> }`
//!   — `sps`, `pps`: one NAL each, its header byte first, no start code,
//!   no length; empty but on the key frame. `data`: the other NAL units of
//!   the frame, each after its 4-byte big-endian length (AVCC), no SPS/PPS.
//!
//! The decoder is openh264's own (`openh264::decoder`), fed Annex B built
//! from `sps`/`pps`/`data`: that also checks the AVCC the server builds.
//! The client's `Canvas` with `h264-test` (У3a) is checked by the stand of
//! У3c.
//!
//! The moving picture was calibrated on 192.0.2.36 with openh264 0.9.9 at
//! this crate's settings before these tests were written: on it the
//! encoder is held by its bitrate (frames 31–90 take 1.00 of the ceiling)
//! and comes back at about 38 dB, so a bitrate higher than the ceiling
//! fails the byte tests and 30 dB has a margin. A still picture would take
//! 0.38 of the ceiling at any bitrate and prove nothing.

use super::{bitrate, even, fits, Encoded, Encoder, Frame, Stream};
use nova_remote_protocol::surface::Rect;
use openh264::decoder::Decoder;
use std::sync::OnceLock;
use std::time::Duration;

const W: u32 = 1280;
const H: u32 = 720;
/// Pixels the picture moves a frame.
const PAN: u32 = 4;
/// Frames of the widest pan of these tests.
const FRAMES: u32 = 90;
/// Width of the picture the pan is cut from.
const WIDE: u32 = W + PAN * FRAMES + 8;
/// The ceiling of a 720p region, bytes a second: 0.1 bit a pixel × 30,
/// written out here, not taken from `bitrate`.
const CEILING_720P: f64 = 0.1 * 1280.0 * 720.0 * 30.0 / 8.0;

/// A detailed picture `WIDE`×`H` (BGRA, opaque): smooth colour, texture,
/// blocks with edges and a little grain. Made once: this crate is built
/// without optimisation in the tests.
fn wide() -> &'static [u8] {
    static WIDE_PICTURE: OnceLock<Vec<u8>> = OnceLock::new();
    WIDE_PICTURE.get_or_init(|| {
        let mut px = vec![0u8; (WIDE * H * 4) as usize];
        for y in 0..H {
            for x in 0..WIDE {
                let (fx, fy) = (f64::from(x), f64::from(y));
                let grain = f64::from((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)).wrapping_mul(2_246_822_519) >> 27) - 16.0;
                let tex = 30.0 * (fx * 0.21).sin() * (fy * 0.17).cos();
                let blocks = if ((x / 48) + (y / 40)) % 3 == 0 { 40.0 } else { 0.0 };
                let c = |v: f64| (v + tex + blocks + grain * 0.15).clamp(0.0, 255.0) as u8;
                let r = c(120.0 + 80.0 * (fx / 97.0).sin() * (fy / 61.0).cos());
                let g = c(40.0 + 160.0 * fy / f64::from(H));
                let b = c(128.0 + 90.0 * ((fx + fy) / 73.0).cos());
                let i = ((y * WIDE + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
        px
    })
}

/// Frame `t` of a film: the wide picture `W`×`H` moved by `PAN` pixels a
/// frame, with a moving wave and fresh grain over it (as a film changes
/// besides moving). Contiguous BGRA.
fn film(t: u32) -> Vec<u8> {
    let x0 = (PAN * t) % (PAN * FRAMES);
    let src = wide();
    let mut out = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        let start = ((y * WIDE + x0) * 4) as usize;
        out.extend_from_slice(&src[start..start + (W * 4) as usize]);
    }
    // The wave is separable: a sine a column times a cosine a row.
    let cols: Vec<f64> = (0..W).map(|x| 6.0 * (f64::from(x) / 37.0 + f64::from(t) * 0.4).sin()).collect();
    for y in 0..H {
        let row = (f64::from(y) / 29.0 - f64::from(t) * 0.3).cos();
        for x in 0..W {
            let n = f64::from((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503) ^ t.wrapping_mul(97_531)).wrapping_mul(2_246_822_519) >> 27) - 16.0;
            let d = 0.15 * n + cols[x as usize] * row;
            let i = ((y * W + x) * 4) as usize;
            for c in &mut out[i..i + 3] {
                *c = (f64::from(*c) + d).clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// A picture `w`×`h`, cut from the wide one at its left.
fn still(w: u32, h: u32) -> Vec<u8> {
    let src = wide();
    (0..h).flat_map(|y| {
        let start = ((y * WIDE) * 4) as usize;
        src[start..start + (w * 4) as usize].iter().copied()
    })
    .collect()
}

/// The time of frame `i` at 30 frames a second.
fn at30(i: u32) -> Duration {
    Duration::from_millis(u64::from(i) * 1000 / 30)
}

/// `w`×`h` contiguous BGRA `px` encoded as the region at (0, 0).
fn encode(encoder: &mut Encoder, px: &[u8], w: u32, h: u32, at: Duration) -> Encoded {
    encoder.encode(px, w as usize * 4, Rect::new(0, 0, w, h), at).unwrap_or_else(|e| panic!("a {w}×{h} frame is encoded: {e}"))
}

/// The NAL units of `data`, split by their 4-byte lengths; panics if the
/// lengths do not cover `data` exactly.
fn units(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        assert!(rest.len() >= 4, "a NAL length is 4 bytes, {} left", rest.len());
        let n = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        assert!(n > 0 && n <= rest.len() - 4, "NAL length {n} with {} bytes after it", rest.len() - 4);
        out.push(&rest[4..4 + n]);
        rest = &rest[4 + n..];
    }
    out
}

/// The type of a NAL unit: 1 a slice of a frame that is not key, 5 a key
/// frame's slice, 6 SEI, 7 SPS, 8 PPS.
fn kind(unit: &[u8]) -> u8 {
    assert_eq!(unit[0] & 0x80, 0, "a NAL header first, not a start code: {:02x?}", &unit[..unit.len().min(4)]);
    unit[0] & 0x1f
}

/// The types of the NAL units of `data`.
fn kinds(data: &[u8]) -> Vec<u8> {
    units(data).into_iter().map(kind).collect()
}

/// The `slice_type` of each slice of `data` modulo 5: 0 P, 2 I.
fn slice_types(data: &[u8]) -> Vec<u32> {
    units(data)
        .into_iter()
        .filter(|u| matches!(kind(u), 1 | 5))
        .map(|u| {
            let mut r = Bits::of(u);
            r.ue(); // first_mb_in_slice
            r.ue() % 5
        })
        .collect()
}

/// Whether the encoded frame is a key frame by what it carries: an IDR
/// slice in `data`.
fn is_key(e: &Encoded) -> bool {
    kinds(&e.data).contains(&5)
}

/// `e` as Annex B, as a decoder reads a stream: start codes before SPS,
/// PPS and each unit of `data`.
fn annex_b(e: &Encoded) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in [&e.sps[..], &e.pps[..]].into_iter().filter(|u| !u.is_empty()).chain(units(&e.data)) {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(unit);
    }
    out
}

/// What the client shows of `e`: its frame decoded by openh264, RGB.
fn decode(decoder: &mut Decoder, e: &Encoded, w: u32, h: u32) -> Vec<u8> {
    let yuv = decoder.decode(&annex_b(e)).unwrap_or_else(|err| panic!("the frame is decoded: {err}")).expect("a frame comes out of each packet");
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    yuv.write_rgb8(&mut rgb);
    rgb
}

/// PSNR of `rgb` against the BGRA source `bgra`, over the colour.
fn psnr(bgra: &[u8], rgb: &[u8]) -> f64 {
    assert_eq!(bgra.len() / 4, rgb.len() / 3, "the decoded frame has the region's pixels");
    let mut sum = 0.0;
    for (s, d) in bgra.as_chunks::<4>().0.iter().zip(rgb.as_chunks::<3>().0) {
        for (a, b) in [(s[2], d[0]), (s[1], d[1]), (s[0], d[2])] {
            let e = f64::from(a) - f64::from(b);
            sum += e * e;
        }
    }
    if sum == 0.0 {
        return f64::INFINITY;
    }
    10.0 * (255.0 * 255.0 / (sum / (rgb.len() as f64))).log10()
}

/// The bits of an SPS after its NAL header, emulation prevention removed.
struct Bits {
    bytes: Vec<u8>,
    pos: usize,
}

impl Bits {
    fn of(sps: &[u8]) -> Self {
        let (mut bytes, mut zeros) = (Vec::new(), 0);
        for &b in &sps[1..] {
            if zeros >= 2 && b == 3 {
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            bytes.push(b);
        }
        Self { bytes, pos: 0 }
    }

    fn bit(&mut self) -> u32 {
        let byte = *self.bytes.get(self.pos / 8).expect("the SPS goes on");
        self.pos += 1;
        u32::from((byte >> (7 - (self.pos - 1) % 8)) & 1)
    }

    fn u(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |a, _| (a << 1) | self.bit())
    }

    /// Exp-Golomb, unsigned.
    fn ue(&mut self) -> u32 {
        let mut zeros = 0;
        while self.bit() == 0 {
            zeros += 1;
        }
        (1u32 << zeros) - 1 + self.u(zeros)
    }
}

/// What an SPS says that these tests check.
#[derive(Debug)]
struct Sps {
    profile_idc: u32,
    constraint_set1: bool,
    width: u32,
    height: u32,
    /// `video_full_range_flag`, `matrix_coefficients`; `None` without
    /// a video signal type or a colour description in the VUI.
    colour: Option<(u32, u32)>,
}

/// `sps` read up to the colour description of its VUI (H.264 7.3.2.1.1,
/// E.1.1).
fn sps(sps: &[u8]) -> Sps {
    assert_eq!(kind(sps), 7, "the SPS is an SPS");
    let mut r = Bits::of(sps);
    let profile_idc = r.u(8);
    let constraints = r.u(8);
    let _level = r.u(8);
    r.ue(); // seq_parameter_set_id
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile_idc) {
        let chroma = r.ue();
        if chroma == 3 {
            r.bit();
        }
        r.ue();
        r.ue();
        r.bit();
        assert_eq!(r.bit(), 0, "no scaling matrix in the SPS of this test");
    }
    r.ue(); // log2_max_frame_num_minus4
    match r.ue() {
        0 => {
            r.ue();
        }
        1 => {
            r.bit();
            r.ue();
            r.ue();
            for _ in 0..r.ue() {
                r.ue();
            }
        }
        _ => {}
    }
    r.ue(); // max_num_ref_frames
    r.bit(); // gaps_in_frame_num_value_allowed_flag
    let (mbs_w, maps_h) = (r.ue() + 1, r.ue() + 1);
    let frame_mbs_only = r.bit();
    if frame_mbs_only == 0 {
        r.bit();
    }
    r.bit(); // direct_8x8_inference_flag
    let (mut crop_right, mut crop_bottom) = (0, 0);
    if r.bit() == 1 {
        r.ue();
        crop_right = r.ue();
        r.ue();
        crop_bottom = r.ue();
    }
    let width = mbs_w * 16 - 2 * crop_right;
    let height = maps_h * 16 * (2 - frame_mbs_only) - 2 * (2 - frame_mbs_only) * crop_bottom;
    let mut colour = None;
    if r.bit() == 1 {
        if r.bit() == 1 && r.u(8) == 255 {
            r.u(16);
            r.u(16);
        }
        if r.bit() == 1 {
            r.bit();
        }
        if r.bit() == 1 {
            r.u(3); // video_format
            let full = r.bit();
            if r.bit() == 1 {
                let (_primaries, _transfer, matrix) = (r.u(8), r.u(8), r.u(8));
                colour = Some((full, matrix));
            }
        }
    }
    Sps { profile_idc, constraint_set1: constraints & 0x40 != 0, width, height, colour }
}

/// Acceptance У3b (3): the first frame of a stream is a key frame with its
/// parameters apart — SPS and PPS one NAL each, without start codes — and
/// the frame itself as NAL units after 4-byte lengths, without SPS/PPS; a
/// decoder reads it as a frame of the region's size.
#[test]
fn first_frame_is_key_with_params() {
    let (w, h) = (640, 360);
    let mut encoder = Encoder::new(w, h).expect("an encoder for a 640×360 region");
    let px = still(w, h);
    let first = encode(&mut encoder, &px, w, h, Duration::ZERO);

    assert!(!first.sps.is_empty() && !first.pps.is_empty(), "the key frame carries SPS and PPS");
    assert_eq!(kind(&first.sps), 7, "`sps` is one SPS: {:02x?}", first.sps);
    assert_eq!(kind(&first.pps), 8, "`pps` is one PPS: {:02x?}", first.pps);
    for (name, unit) in [("sps", &first.sps), ("pps", &first.pps)] {
        assert!(!unit.starts_with(&[0, 0, 1]) && !unit.starts_with(&[0, 0, 0, 1]), "`{name}` has no start code");
    }
    let kinds = kinds(&first.data);
    assert!(kinds.contains(&5), "the first frame is a key frame (IDR slice), units {kinds:?}");
    assert!(kinds.iter().all(|k| matches!(k, 5 | 6)), "`data` has the frame's units only, no SPS/PPS, no other slice: {kinds:?}");

    let mut decoder = Decoder::new().expect("openh264 decoder");
    let rgb = decode(&mut decoder, &first, w, h);
    assert!(psnr(&px, &rgb) > 30.0, "the key frame decodes to the region, {:.1} dB", psnr(&px, &rgb));
}

/// Acceptance У3b (1), (4): a key frame only at the start of a stream —
/// no periodic ones (`intra_frame_period` 0), none on a scene change
/// (`scene_change_detect(false)`), no frame skipped (`skip_frames(false)`):
/// every following frame is a frame that is not key, with no parameters.
#[test]
fn next_frames_are_not_key() {
    let (w, h) = (640, 360);
    let mut encoder = Encoder::new(w, h).expect("an encoder for a 640×360 region");
    let a = still(w, h);
    // The scene changes at frame 10: every colour turned over.
    let b: Vec<u8> = a.iter().enumerate().map(|(i, &v)| if i % 4 == 3 { 255 } else { 255 - v }).collect();
    let mut decoder = Decoder::new().expect("openh264 decoder");
    for i in 0..40u32 {
        let px = if i < 10 { &a } else { &b };
        let e = encode(&mut encoder, px, w, h, at30(i));
        if i == 0 {
            assert!(is_key(&e), "frame 0 is the key frame");
        } else {
            assert!(e.sps.is_empty() && e.pps.is_empty(), "frame {i} carries no SPS/PPS");
            let kinds = kinds(&e.data);
            assert!(!kinds.is_empty(), "frame {i} was not skipped");
            assert!(kinds.contains(&1) && !kinds.contains(&5), "frame {i} is not a key frame (scene change at 10): {kinds:?}");
            let types = slice_types(&e.data);
            assert!(types.iter().all(|&t| t == 0), "frame {i}: P slices only, no I frame on the scene change (slice types {types:?})");
        }
        let rgb = decode(&mut decoder, &e, w, h);
        if i == 39 {
            assert!(psnr(px, &rgb) > 30.0, "after the scene change the frames still follow it, {:.1} dB", psnr(px, &rgb));
        }
    }
}

/// Acceptance У3b (1): no frame is skipped by the encoder
/// (`skip_frames(false)`): the pace drops frames before encoding, so each
/// frame given to the encoder comes out, even fresh noise far over the
/// bitrate of a 64×64 region.
#[test]
fn no_frame_skipped_on_noise() {
    let (w, h) = (64u32, 64u32);
    let mut encoder = Encoder::new(w, h).expect("an encoder for 64×64");
    let mut seed = 0x9e37_79b9_u32;
    for i in 0..60u32 {
        let px: Vec<u8> = (0..w * h * 4)
            .map(|j| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                if j % 4 == 3 { 255 } else { (seed >> 24) as u8 }
            })
            .collect();
        let e = encode(&mut encoder, &px, w, h, at30(i));
        assert!(!kinds(&e.data).is_empty(), "frame {i} of noise was not skipped");
    }
}

/// Acceptance У3b (1), (2): the SPS is Constrained Baseline, names the
/// region's size, and carries the VUI of BT.601 limited range —
/// `matrix_coefficients` 5 or 6, `video_full_range_flag` 0 — so that the
/// Mac converts back by the same matrix. If this fails because openh264
/// does not write the VUI, У3b stops and reports before У3d.
#[test]
fn sps_carries_vui_bt601() {
    for (w, h) in [(640, 360), (1280, 720)] {
        let mut encoder = Encoder::new(w, h).unwrap_or_else(|e| panic!("an encoder for {w}×{h}: {e}"));
        let first = encode(&mut encoder, &still(w, h), w, h, Duration::ZERO);
        let s = sps(&first.sps);
        assert_eq!(s.profile_idc, 66, "{w}×{h}: Baseline profile, {s:?}");
        assert!(s.constraint_set1, "{w}×{h}: constraint_set1, so Constrained Baseline, {s:?}");
        assert_eq!((s.width, s.height), (w, h), "{w}×{h}: the SPS names the region's size");
        let (full, matrix) = s.colour.unwrap_or_else(|| panic!("{w}×{h}: the SPS has a VUI with a colour description, {s:?}"));
        assert!(matrix == 5 || matrix == 6, "{w}×{h}: matrix_coefficients BT.601 (5 or 6), got {matrix}");
        assert_eq!(full, 0, "{w}×{h}: video_full_range_flag 0 (16–235)");
    }
}

/// Acceptance У3b (4): the even rectangle — `x' = x + x mod 2`,
/// `w' = (x + w − x')` down to even, the same along `y` — in all four
/// combinations of the parity of `x` and `w` (and of `y` and `h`): sides
/// even, start even, never past the region's right or bottom edge.
#[test]
fn odd_rect_is_cut_even() {
    // (start, length) → (start', length').
    let cases = [((10, 100), (10, 100)), ((10, 101), (10, 100)), ((11, 100), (12, 98)), ((11, 101), (12, 100))];
    for ((x, w), (ex, ew)) in cases {
        for ((y, h), (ey, eh)) in cases {
            let r = Rect::new(x, y, w, h);
            let e = even(r);
            assert_eq!(e, Rect::new(ex, ey, ew, eh), "even({r:?})");
            assert!([e.x, e.y, e.w, e.h].iter().all(|v| v.is_multiple_of(2)), "even({r:?}) = {e:?} is even");
            assert!(e.x >= r.x && e.y >= r.y, "even({r:?}) = {e:?} starts inside");
            assert!(e.x + e.w <= r.x + r.w && e.y + e.h <= r.y + r.h, "even({r:?}) = {e:?} ends inside");
        }
    }
    // A side of one pixel at an odd start has nothing even inside it: an
    // empty rectangle, not an overflow.
    let thin = even(Rect::new(11, 11, 1, 1));
    assert_eq!((thin.w, thin.h), (0, 0), "even of 1×1 at (11, 11) is empty: {thin:?}");
    assert!(thin.x + thin.w <= 12 && thin.y + thin.h <= 12, "and still inside: {thin:?}");
    assert!(!fits(thin), "an empty rectangle does not go as H.264");
}

/// Acceptance У3b (4): H.264 only for regions with both sides ≥ 64, the
/// larger side ≤ 3840 and the smaller ≤ 2160 (openh264 0.9.9 refuses more
/// in `Encoder::reinit`); smaller or larger goes another way.
#[test]
fn size_limits() {
    for (w, h) in [(64, 64), (3840, 2160), (2160, 3840), (1280, 720), (64, 3840), (3840, 64)] {
        assert!(fits(Rect::new(0, 0, w, h)), "{w}×{h} goes as H.264");
    }
    for (w, h) in [
        (63, 64),
        (64, 63),
        (4096, 2304),
        (2304, 4096),
        (3842, 2160),
        (3840, 2162),
        (2162, 3840),
        (2160, 3842),
        (2162, 2162),
        (5120, 2880),
        (0, 0),
    ] {
        assert!(!fits(Rect::new(0, 0, w, h)), "{w}×{h} does not go as H.264");
    }
    // The place of the region does not matter, its size does.
    assert!(fits(Rect::new(1000, 500, 64, 64)), "64×64 away from the corner goes as H.264");
}

/// Acceptance У3b (1): the constant bitrate is 0.1 bit a pixel × w × h ×
/// 30 (2.8 Mbit/s at 720p), by the region's size only.
#[test]
fn bitrate_is_tenth_bit_a_pixel_at_30() {
    assert_eq!(bitrate(Rect::new(0, 0, 1280, 720)), 2_764_800);
    assert_eq!(bitrate(Rect::new(0, 0, 64, 64)), 12_288);
    assert_eq!(bitrate(Rect::new(300, 200, 640, 360)), 691_200, "the place does not matter");
}

/// Acceptance У3b (4): the key of a stream is (window, even rectangle,
/// `generation`); a key that does not match starts a new stream — region
/// moved, resized, new memory of the window — with a number from the
/// connection's counter, `seq` 0, a new encoder; the same key goes on,
/// even when the detector's rectangle differs only by its odd edge.
#[test]
fn stream_key_change_starts_new() {
    let mut streams = 0u32;
    let mut s = Stream::default();
    let rect = Rect::new(100, 50, 640, 360);

    let first = s.next(rect, 7, &mut streams);
    assert!(first.new, "the first frame starts a stream");
    assert_eq!((first.seq, first.rect), (0, rect));
    for seq in 1..4 {
        let f = s.next(rect, 7, &mut streams);
        assert_eq!((f.stream, f.seq, f.new), (first.stream, seq, false), "the same key goes on");
    }
    // An odd edge more: the same even rectangle, the same stream.
    let f = s.next(Rect::new(100, 50, 641, 361), 7, &mut streams);
    assert_eq!((f.stream, f.seq, f.new, f.rect), (first.stream, 4, false, rect), "the detector's odd edge is not a new key");

    let mut last = first.stream;
    for (why, r, generation) in [
        ("moved", Rect::new(200, 50, 640, 360), 7),
        ("resized", Rect::new(200, 50, 320, 180), 7),
        ("new memory of the window", Rect::new(200, 50, 320, 180), 8),
    ] {
        let f = s.next(r, generation, &mut streams);
        assert!(f.new, "{why}: a new stream");
        assert_eq!((f.seq, f.rect), (0, even(r)), "{why}: from frame 0");
        assert_ne!(f.stream, last, "{why}: another number");
        last = f.stream;
        let g = s.next(r, generation, &mut streams);
        assert_eq!((g.stream, g.seq, g.new), (f.stream, 1, false), "{why}: then it goes on");
    }
}

/// Acceptance У3b (4): the number of a stream comes from the connection's
/// counter, so two windows' streams never share one.
#[test]
fn streams_of_two_windows_never_share_a_number() {
    let mut streams = 0u32;
    let (mut a, mut b) = (Stream::default(), Stream::default());
    let rect = Rect::new(0, 0, 640, 360);
    let mut seen = Vec::new();
    for round in 0..5 {
        for s in [&mut a, &mut b] {
            let f = s.next(rect, 1, &mut streams);
            assert!(f.new, "round {round}: a new stream after close");
            assert!(!seen.contains(&f.stream), "stream {} given twice: {seen:?}", f.stream);
            seen.push(f.stream);
            s.close();
        }
    }
}

/// Acceptance У3b (4): «new stream» marked explicitly (`Resend`, a frame
/// that did not go, …) with the key unchanged: the next frame is frame 0
/// of a new stream, a key frame of a new encoder; two marks in a row are
/// one new stream.
#[test]
fn explicit_new_starts_new_with_key() {
    let mut streams = 0u32;
    let mut s = Stream::default();
    let rect = Rect::new(0, 0, 640, 360);
    let first = s.next(rect, 1, &mut streams);
    let _ = s.next(rect, 1, &mut streams);
    s.close();
    s.close();
    let f = s.next(rect, 1, &mut streams);
    assert!(f.new, "after close the same key starts a new stream");
    assert_eq!(f.seq, 0);
    assert_ne!(f.stream, first.stream, "with another number");
    let g = s.next(rect, 1, &mut streams);
    assert_eq!((g.stream, g.seq, g.new), (f.stream, 1, false), "and goes on: the second mark did not open one more");

    // The new stream is a new encoder: its first frame is a key frame
    // again, with parameters, while the old encoder only goes on with P.
    let (w, h) = (rect.w, rect.h);
    let px = still(w, h);
    let mut old = Encoder::new(w, h).expect("encoder");
    assert!(is_key(&encode(&mut old, &px, w, h, at30(0))));
    assert!(!is_key(&encode(&mut old, &px, w, h, at30(1))), "an encoder makes one key frame");
    let mut new = Encoder::new(w, h).expect("encoder");
    let key = encode(&mut new, &px, w, h, at30(2));
    assert!(is_key(&key) && !key.sps.is_empty(), "the new stream's encoder starts with a key frame");
}

/// Acceptance У3b: a detailed 1280×720 picture moving 4 px a frame comes
/// back through a decoder at 30 dB on average at the constant bitrate.
#[test]
fn roundtrip_psnr_on_pan() {
    let mut encoder = Encoder::new(W, H).expect("an encoder for 1280×720");
    let mut decoder = Decoder::new().expect("openh264 decoder");
    let frames = 60;
    let mut sum = 0.0;
    for i in 0..frames {
        let px = film(i);
        let e = encode(&mut encoder, &px, W, H, at30(i));
        let p = psnr(&px, &decode(&mut decoder, &e, W, H));
        sum += p;
    }
    let mean = sum / f64::from(frames);
    assert!(mean >= 30.0, "mean PSNR {mean:.2} dB over {frames} frames");
}

/// Acceptance У3b: the pan at 720p30 stays at the ceiling — frames 31–90
/// (two seconds) take at most 1.2 × the ceiling's bytes; the key frame
/// apart; no frame skipped, no key frame after the first.
#[test]
fn pan_720p30_within_ceiling() {
    let mut encoder = Encoder::new(W, H).expect("an encoder for 1280×720");
    let ceiling = CEILING_720P;
    let mut bytes = 0usize;
    for i in 0..FRAMES {
        let e = encode(&mut encoder, &film(i), W, H, at30(i));
        assert!(!e.data.is_empty(), "frame {i} was not skipped");
        assert_eq!(is_key(&e), i == 0, "frame {i}: a key frame only first");
        if i >= 30 {
            bytes += e.sps.len() + e.pps.len() + e.data.len();
        }
    }
    let seconds = f64::from(FRAMES - 30) / 30.0;
    let ratio = bytes as f64 / (ceiling * seconds);
    assert!(ratio <= 1.2, "frames 31–90 took {bytes} bytes, {ratio:.3} of the ceiling ({ceiling} B/s × {seconds} s)");
}

/// Acceptance У3b (1): frames 33 and 50 ms apart in turn, each with the
/// time of its commit: bytes a second stay at most 1.2 × the ceiling.
#[test]
fn bitrate_holds_with_uneven_frames() {
    let mut encoder = Encoder::new(W, H).expect("an encoder for 1280×720");
    let ceiling = CEILING_720P;
    let (mut at, mut from, mut bytes) = (0u64, 0u64, 0usize);
    for i in 0..FRAMES {
        let e = encode(&mut encoder, &film(i), W, H, Duration::from_millis(at));
        assert!(!e.data.is_empty(), "frame {i} was not skipped");
        if i == 30 {
            from = at;
        }
        if i >= 30 {
            bytes += e.sps.len() + e.pps.len() + e.data.len();
        }
        at += if i % 2 == 0 { 33 } else { 50 };
    }
    let seconds = (at - from) as f64 / 1000.0;
    let rate = bytes as f64 / seconds;
    assert!(rate <= ceiling * 1.2, "{rate:.0} B/s over {seconds} s, {:.3} of the ceiling {ceiling} B/s", rate / ceiling);
}

/// Acceptance У3b (2): the rows of the rectangle are taken out of the
/// window's memory (a row a window's width apart) into a contiguous
/// buffer: a region encoded from inside a wider window is the same, byte
/// for byte, as the same pixels encoded from a buffer of their own.
#[test]
fn stride_copy_equals_contiguous() {
    let (w, h) = (640u32, 360u32);
    let rect = Rect::new(38, 22, w, h);
    // A window 1000 pixels wide and 400 high, with 12 bytes after each row.
    let (win_w, win_h, pad) = (1000u32, 400u32, 12usize);
    let stride = win_w as usize * 4 + pad;
    let mut window = vec![0u8; stride * win_h as usize];
    // Around the region: other pixels, which must not get into it.
    for (i, b) in window.iter_mut().enumerate() {
        *b = (i.wrapping_mul(31) % 251) as u8;
    }
    let contiguous: Vec<Vec<u8>> = (0..3u32)
        .map(|t| {
            let px = film(t);
            (0..h).flat_map(|y| px[(y * W * 4) as usize..((y * W + w) * 4) as usize].iter().copied()).collect()
        })
        .collect();

    // Three frames, the same in both: the window holds the last only, so
    // each frame is copied in before it is encoded.
    let (mut a, mut b) = (Encoder::new(w, h).expect("encoder"), Encoder::new(w, h).expect("encoder"));
    for (t, frame) in contiguous.iter().enumerate() {
        for y in 0..h as usize {
            let dst = (rect.y as usize + y) * stride + rect.x as usize * 4;
            window[dst..dst + (w * 4) as usize].copy_from_slice(&frame[y * (w * 4) as usize..(y + 1) * (w * 4) as usize]);
        }
        let from_window = a.encode(&window, stride, rect, at30(t as u32)).expect("encoded from the window");
        let from_buffer = encode(&mut b, frame, w, h, at30(t as u32));
        assert!(from_window.sps == from_buffer.sps && from_window.pps == from_buffer.pps, "frame {t}: the same parameters");
        assert!(from_window.data == from_buffer.data, "frame {t}: the same bytes from the window and from a buffer of its own");
    }
}

/// The error paths: a rectangle not in the rows, or of another size than
/// the encoder's, is an error naming it — not a panic, not a silent new
/// key frame (openh264 itself would re-open at the new size with an IDR).
#[test]
fn rect_not_in_rows_or_other_size_is_error() {
    let (w, h) = (64u32, 64u32);
    let mut encoder = Encoder::new(w, h).expect("encoder");
    let stride = 100 * 4;
    let rows = vec![128u8; stride * 80];
    for rect in [Rect::new(40, 0, 64, 64), Rect::new(0, 20, 64, 64), Rect::new(u32::MAX - 10, 0, 64, 64)] {
        let err = encoder.encode(&rows, stride, rect, Duration::ZERO).err().unwrap_or_else(|| panic!("{rect:?} is not in 100×80 rows"));
        assert!(err.contains(&rect.w.to_string()) && err.contains(&rect.x.to_string()), "the error names {rect:?}: {err}");
    }
    let first = encoder.encode(&rows, stride, Rect::new(0, 0, w, h), Duration::ZERO).expect("64×64 in the rows");
    assert!(is_key(&first));
    let other = Rect::new(0, 0, 96, 64);
    let err = encoder.encode(&rows, stride, other, at30(1)).err().unwrap_or_else(|| panic!("{other:?} is not the encoder's size"));
    assert!(err.contains("96"), "the error names the size: {err}");
    let next = encoder.encode(&rows, stride, Rect::new(0, 0, w, h), at30(2)).expect("the encoder goes on");
    assert!(!is_key(&next), "the refused frame did not start the stream again");
}

/// `Frame` is what the daemon reads from `Stream::next`; its fields are
/// public. (Compile-time check of the shape the tests above rely on.)
#[allow(dead_code)] // only compiled, never called: it checks the fields' types
fn frame_fields(f: Frame) -> (u32, u32, Rect, bool) {
    (f.stream, f.seq, f.rect, f.new)
}
