// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! У3g: a `Resend` breaks an H.264 stream only before the
//! client presented its key frame; an empty frame of the encoder (a frame
//! it skips) is no frame. The stand and the rest of the contract: `t_h264.rs`.
//!
//! The contract these tests call, beyond У3c's:
//! - A stream's `key_serial`: the serial of the commit whose key
//!   `Tile::H264` went to the client. `Presented { id, serial }` with that
//!   serial marks the window's open stream shown, whether the daemon has a
//!   pacer or not (the stand has none: `heard_client(Presented)` must not
//!   keep it inside `self.pacer.as_mut()`). A `Presented` of an earlier
//!   commit (before the key, or of an older stream) shows nothing.
//! - `Resend` with the open stream shown: the stream closes, the window
//!   goes whole without loss, the region's next frame is the key of a new
//!   stream; `broken_streams` stays, H.264 stays on. Not shown: as before,
//!   `broken_streams` + 1, the third → H.264 off for the connection.
//! - `H264Stage::Skip`, a new variant of `H264Stage`: asked on the blocking
//!   thread after `Encode` and right before `h264::Encoder::encode`. `Err(_)`
//!   → the encoder is not called and its output is empty (no SPS, PPS or
//!   NAL), as openh264 gives for a frame it skips, its own frame number not
//!   moved; `Ok(())` → the encoder as it is. An empty output is no frame:
//!   no `Tile::H264`, the region of that commit as if none of its tiles
//!   changed (nothing lossy, nothing lossless over it), the stream not
//!   closed and its `seq` not moved; no warn, the encoder not failed.
//!
//! Window ids 69xx.

use super::*;
use std::sync::atomic::AtomicU32;

/// The serial of the last commit of window `id`.
fn serial_of(st: &Stand, id: SurfaceId) -> u64 {
    st.rig.wins[&id].serial
}

/// A window on the stand whose film went H.264: its first frame (the key)
/// with the serial of the commit that carried it, and that commit's time.
async fn keyed(st: &mut Stand, id: SurfaceId, from: Instant) -> (Vid, u64, Instant) {
    let (key, at) = st.h264_flowing(id, REGION, from).await;
    assert!(key.key && key.seq == 0, "the harness: the first H.264 frame of the film is a key: {key:?}");
    (key, serial_of(st, id), at)
}

/// A window `id` of the stand, its first commit whole, without loss.
async fn opened(st: &mut Stand, id: SurfaceId) -> Instant {
    st.window(id, W, H);
    let t0 = st.rig.t0;
    let first = st.commit(id, Rect::new(0, 0, W, H), t0).await;
    assert!(h264s(&first).is_empty(), "the harness: the first commit, whole, goes without loss");
    t0
}

fn presented(st: &mut Stand, id: SurfaceId, serial: u64) {
    st.rig.s.heard_client(&surface::ToServer::Presented { id, serial });
}

/// After a `Resend`: the client lost its copy; the next commits of the film
/// draw the window whole again and, a commit or two on, a key of a stream
/// above `old`. That key, its commit's serial and time.
async fn whole_then_key(st: &mut Stand, id: SurfaceId, old: Vid, mut last: Instant) -> (Vid, u64, Instant) {
    st.rig.wins.get_mut(&id).unwrap().canvas.pixels.fill(0);
    for k in 0..3 {
        last += STEP;
        st.rig.noise(id, REGION);
        let c = st.commit(id, REGION, last).await;
        if k == 0 {
            assert!(st.exact_outside(id, REGION), "the commit after the Resend draws the whole window again, without loss");
        }
        assert!(jpegs(&c).is_empty(), "commit {k} after the Resend: no JPEG, H.264 stays on");
        if let Some(&v) = h264s(&c).first() {
            assert!(v.key && v.seq == 0 && v.stream > old.stream, "after the Resend a new stream from a key: {v:?} after {old:?}");
            return (v, serial_of(st, id), last);
        }
    }
    panic!("{id:?}: a commit or two after the Resend the region goes H.264 again, from a key");
}

/// Acceptance: the client presented the commit of the stream's key, then a
/// few P frames went, then a `Resend` (its texture let go, the Mac woke) →
/// the stream closes (debug with its reason), the window goes whole, the
/// next frame is a key of a new stream, `broken_streams` stays 0. Three
/// such in a row → H.264 stays on, the film goes on H.264.
#[tokio::test]
async fn resend_after_key_presented_breaks_nothing() {
    const ID: SurfaceId = SurfaceId(6901);
    let (lines, _guard) = catch();
    let mut st = Stand::new(Some(&h264_client())).await;
    let t0 = opened(&mut st, ID).await;
    let (mut key, mut serial, mut last) = keyed(&mut st, ID, t0 + STEP).await;
    for i in 1..=3u8 {
        presented(&mut st, ID, serial);
        let (more, at) = st.film_n(ID, REGION, last + STEP, 3).await;
        let tail = more.iter().flat_map(|c| h264s(c)).collect::<Vec<_>>();
        assert!(tail.iter().all(|v| v.stream == key.stream && !v.key), "the harness: P frames of stream {} after its key: {tail:?}", key.stream);
        let before = about(&lines, Level::DEBUG, ID).len();
        st.rig.s.heard_client(&surface::ToServer::Resend { id: ID });
        assert_eq!(st.rig.s.broken_streams, 0, "Resend {i} after the key of stream {} was presented breaks no stream", key.stream);
        assert!(!st.rig.s.h264_off, "Resend {i} after the key was presented: H.264 stays on");
        let closed = since(&lines, Level::DEBUG, ID, before);
        assert!(
            closed.iter().any(|l| l.contains("stream=") && l.contains("reason=")),
            "debug: the shown stream of {ID:?} closed by the Resend, with its reason; logged: {closed:?}"
        );
        (key, serial, last) = whole_then_key(&mut st, ID, key, at).await;
    }
    assert_eq!(st.rig.s.broken_streams, 0, "three Resends after their keys were presented: no broken stream");
    assert!(!st.rig.s.h264_off, "three Resends after their keys were presented: H.264 not off for the connection");
    let (film, _) = st.film_n(ID, REGION, last + STEP, 5).await;
    assert!(film.iter().all(|c| h264s(c).len() == 1), "the film goes on H.264 after the three Resends");
}

/// Acceptance: a `Presented` of a later commit of the stream (its key
/// presented before it, the client presents in order) shows the stream as
/// well: the `Resend` then breaks nothing.
#[tokio::test]
async fn presented_after_key_shows_stream() {
    const ID: SurfaceId = SurfaceId(6911);
    let mut st = Stand::new(Some(&h264_client())).await;
    let t0 = opened(&mut st, ID).await;
    let (_, _, last) = keyed(&mut st, ID, t0 + STEP).await;
    let (more, _) = st.film_n(ID, REGION, last + STEP, 2).await;
    assert!(more.iter().all(|c| h264s(c).len() == 1), "the harness: two P frames after the key");
    let shown = serial_of(&st, ID);
    presented(&mut st, ID, shown);
    st.rig.s.heard_client(&surface::ToServer::Resend { id: ID });
    assert_eq!(st.rig.s.broken_streams, 0, "a Presented of a commit after the key: the Resend breaks no stream");
}

/// Acceptance: a `Resend` before the client presented the key of the open
/// stream counts as before: (a) only the commit before the key presented
/// → `broken_streams` 1; (b) the key of the old stream presented, not that
/// of the new one → the Resend of the new stream counts too; a Presented
/// of the old stream's commit shows nothing of the new.
#[tokio::test]
async fn resend_before_key_presented_breaks_stream() {
    const ID: SurfaceId = SurfaceId(6921);
    let (lines, _guard) = catch();
    let mut st = Stand::new(Some(&h264_client())).await;
    let t0 = opened(&mut st, ID).await;
    let (old, key_serial, last) = keyed(&mut st, ID, t0 + STEP).await;
    presented(&mut st, ID, key_serial - 1);
    let infos = about(&lines, Level::INFO, ID).len();
    st.rig.s.heard_client(&surface::ToServer::Resend { id: ID });
    assert_eq!(st.rig.s.broken_streams, 1, "(a) a Presented of the commit before the key shows nothing: the Resend breaks the stream");
    let said = since(&lines, Level::INFO, ID, infos);
    assert!(said.iter().any(|l| l.contains("stream=")), "info: the Resend broke the stream of {ID:?}, with `stream`; logged: {said:?}");

    let (second, serial, last) = whole_then_key(&mut st, ID, old, last).await;
    presented(&mut st, ID, serial);
    st.rig.s.heard_client(&surface::ToServer::Resend { id: ID });
    assert_eq!(st.rig.s.broken_streams, 1, "(b) the key of stream {} presented: its Resend breaks nothing", second.stream);
    let (third, _, _) = whole_then_key(&mut st, ID, second, last).await;
    presented(&mut st, ID, serial);
    st.rig.s.heard_client(&surface::ToServer::Resend { id: ID });
    assert_eq!(
        st.rig.s.broken_streams, 2,
        "(b) the key of stream {} not presented (only the older stream's): the Resend breaks it, shown is the stream's, not the window's",
        third.stream
    );
    assert!(!st.rig.s.h264_off, "two broken streams: H.264 still on");
}

// The frame the encoder skips: from here to the end of the file.

const SA: SurfaceId = SurfaceId(6931);
const SB: SurfaceId = SurfaceId(6932);
/// Frames of SA and of SB the encoder is to skip from now on.
static SKIP_A: AtomicU32 = AtomicU32::new(0);
static SKIP_B: AtomicU32 = AtomicU32::new(0);

/// Records each stage; skips as many frames of SA, SB as asked.
fn skipping(id: SurfaceId, stage: H264Stage) -> Result<(), String> {
    record(id, stage)?;
    let left = match id {
        SA => &SKIP_A,
        SB => &SKIP_B,
        _ => return Ok(()),
    };
    // One window a counter: nothing else takes from it meanwhile.
    let skip = stage == H264Stage::Skip && left.load(Ordering::SeqCst) > 0;
    if skip {
        left.fetch_sub(1, Ordering::SeqCst);
    }
    if skip { Err("the test's encoder skips this frame".into()) } else { Ok(()) }
}

/// Acceptance: the encoder skips a frame mid-stream, then two in a row →
/// no `Tile::H264` and nothing else over the region in those commits; the
/// next frame that goes is a P frame of the same stream, `seq` the last
/// sent + 1; no warn, nothing broken or off; the client decodes it all.
#[tokio::test]
async fn skipped_frame_sends_nothing_and_keeps_seq() {
    let (lines, _guard) = catch();
    let mut st = Stand::new(Some(&h264_client())).await;
    st.rig.s.h264_with(skipping);
    let t0 = opened(&mut st, SA).await;
    let (key, _, mut last) = keyed(&mut st, SA, t0 + STEP).await;
    let (film, at) = st.film_n(SA, REGION, last + STEP, 3).await;
    let mut was = film.iter().flat_map(|c| h264s(c)).last().unwrap_or(key);
    last = at;
    for n in [1u32, 2] {
        SKIP_A.store(n, Ordering::SeqCst);
        for k in 0..n {
            last += STEP;
            st.rig.noise(SA, REGION);
            let c = st.commit(SA, REGION, last).await;
            assert!(h264s(&c).is_empty(), "skip {k} of {n}: a frame the encoder skipped sends no Tile::H264: {:?}", h264s(&c));
            assert!(jpegs(&c).is_empty(), "skip {k} of {n}: no JPEG instead of the skipped frame");
            assert!(!pixels_over(&c, &REGION), "skip {k} of {n}: the region goes as unchanged, nothing lossless over it");
        }
        assert_eq!(SKIP_A.load(Ordering::SeqCst), 0, "the harness: the encoder was asked to skip {n} frames and did");
        last += STEP;
        st.rig.noise(SA, REGION);
        let next = h264s(&st.commit(SA, REGION, last).await);
        let next = *next.first().unwrap_or_else(|| panic!("the commit after {n} skipped frames goes H.264"));
        assert!(!next.key, "after {n} skipped frames a P frame, the stream not closed: {next:?} after {was:?}");
        assert_eq!((next.stream, next.seq), (was.stream, was.seq + 1), "after {n} skipped frames: the same stream, seq the last sent + 1");
        was = next;
    }
    assert!(about(&lines, Level::WARN, SA).is_empty(), "a skipped frame is no failure: no warn {:?}", about(&lines, Level::WARN, SA));
    assert_eq!(st.rig.s.broken_streams, 0, "a skipped frame breaks no stream");
    assert!(st.errors[&SA].is_empty(), "the client decodes the chain around the skipped frames: {:?}", st.errors[&SA]);
}

/// Acceptance, its edge: the encoder skips the stream's first frame → no
/// tile; the first frame that goes is still a key, `seq` 0.
#[tokio::test]
async fn skipped_first_frame_next_is_key_seq_0() {
    let mut st = Stand::new(Some(&h264_client())).await;
    st.rig.s.h264_with(skipping);
    let t0 = opened(&mut st, SB).await;
    SKIP_B.store(1, Ordering::SeqCst);
    let (v, _) = st.h264_flowing(SB, REGION, t0 + STEP).await;
    assert_eq!(SKIP_B.load(Ordering::SeqCst), 0, "the harness: the stream's first frame was skipped");
    assert!(v.key && v.seq == 0, "the first frame that goes after a skipped first frame is a key, seq 0: {v:?}");
    assert!(st.errors[&SB].is_empty(), "the client decodes it: {:?}", st.errors[&SB]);
}
