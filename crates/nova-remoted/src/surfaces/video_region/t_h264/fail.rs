// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! У3c: what breaks a region's H.264 stream and what it
//! costs — the client's decoder, `Resend`s, the encoder, a region too
//! big — and where the encoder works (the stand and the contract: `t_h264.rs`).

use super::*;
use nova_remote_tiles::StreamState;
use std::sync::atomic::AtomicBool;

/// openh264 that fails the first key frame it is given: the client's
/// decoder breaking the first stream.
struct FailsFirstKey {
    inner: OpenH264,
    failed: bool,
}

impl FrameDecoder for FailsFirstKey {
    fn start(&mut self, sps: &[u8], pps: &[u8], width: u32, height: u32) -> Result<(), String> {
        if !std::mem::replace(&mut self.failed, true) {
            return Err("the test's decoder broke".into());
        }
        self.inner.start(sps, pps, width, height)
    }

    fn frame(&mut self, data: &[u8]) -> Result<Vec<u8>, String> {
        self.inner.frame(data)
    }
}

/// Acceptance (9) with У3a's count of a stream: the decoder fails on the
/// key frame and 6 more frames of that stream are in flight (the client
/// gets them before the server hears it) → one `Resend` for all seven,
/// the other six thrown away; the server's next frame is a key of a new
/// stream, which decodes; H.264 stays on, one broken stream counted.
#[tokio::test]
async fn inflight_after_decoder_error_one_resend() {
    const ID: SurfaceId = SurfaceId(6771);
    let mut st = Stand::new(Some(&h264_client())).await;
    st.window(ID, W, H);
    st.decoder(ID, Box::new(FailsFirstKey { inner: OpenH264::new(), failed: false }));
    st.strict = false;
    let t0 = st.rig.t0;
    st.commit(ID, WHOLE, t0).await;
    let (mut frames, mut last) = (Vec::new(), t0);
    for k in 1..=3 * HOT as u32 {
        last = t0 + STEP * k;
        st.rig.noise(ID, REGION);
        frames.extend(h264s(&st.commit(ID, REGION, last).await));
        if frames.len() == 7 {
            break;
        }
    }
    assert_eq!(frames.len(), 7, "the harness: the film goes H.264, a key and six frames: {frames:?}");
    assert!(frames[0].key, "the harness: the stream starts with its key: {frames:?}");
    let errors = &st.errors[&ID];
    let resends = errors.iter().filter(|e| e.asks_resend()).count();
    assert_eq!(resends, 1, "one Resend for the broken stream and its frames in flight: {errors:?}");
    assert_eq!(errors.len(), 7, "the key failed, its six frames thrown away: {errors:?}");

    st.rig.s.heard_client(&surface::ToServer::Resend { id: ID });
    assert_eq!(st.rig.s.broken_streams, 1, "the Resend broke one stream");
    let (key, last) = st.h264_flowing(ID, REGION, last + STEP).await;
    assert!(key.key && key.stream > frames[0].stream, "after the Resend a new stream from a key: {key:?} after {:?}", frames[0]);
    st.film_n(ID, REGION, last + STEP, 3).await;
    assert_eq!(st.errors[&ID].len(), 7, "the new stream decodes: {:?}", &st.errors[&ID][7..]);
    let now = st.rig.wins[&ID].canvas.stream.clone();
    assert!(matches!(now, Some(StreamState { id, broken: false, .. }) if id == key.stream), "the client follows the new stream: {now:?}");
    assert!(!st.rig.s.h264_off, "a broken stream does not turn H.264 off");
}

/// The lines at `level` (of any window) logged after the first `from`.
fn all(lines: &Lines, level: Level) -> Vec<String> {
    lines.lock().unwrap().iter().filter(|(l, _)| *l == level).map(|(_, t)| t.clone()).collect()
}

fn names_h264(line: &str) -> bool {
    let line = line.to_lowercase();
    line.contains("h.264") || line.contains("h264")
}

/// Three streams of window `id` broken by `Resend`, each after its film
/// went H.264 again; the time of the last commit.
async fn break_three(st: &mut Stand, id: SurfaceId, mut last: Instant) -> Instant {
    for i in 1..=3u8 {
        st.rig.s.heard_client(&surface::ToServer::Resend { id });
        assert_eq!(st.rig.s.broken_streams, i, "Resend {i}: {i} broken streams");
        if i == 1 {
            st.rig.s.heard_client(&surface::ToServer::Resend { id });
            assert_eq!(st.rig.s.broken_streams, 1, "a Resend while no stream is open breaks none");
        }
        if i < 3 {
            assert!(!st.rig.s.h264_off, "after {i} broken streams H.264 is still on");
            let (v, at) = st.h264_flowing(id, REGION, last + STEP).await;
            assert!(v.key, "after broken stream {i} a new stream from a key: {v:?}");
            last = at;
        }
    }
    last
}

/// Acceptance (9): two broken streams — H.264 still on; the third → info,
/// H.264 off for the connection, its films (this window's, another's) go
/// JPEG from then on.
#[tokio::test]
async fn third_broken_stream_disables_connection() {
    const A: SurfaceId = SurfaceId(6781);
    const B: SurfaceId = SurfaceId(6782);
    let (lines, _guard) = catch();
    let (mut st, _, last) = hot(A, &h264_client()).await;
    st.window(B, W, H);
    st.commit(B, WHOLE, st.rig.t0).await;
    let infos = all(&lines, Level::INFO).len();
    let last = break_three(&mut st, A, last).await;
    assert!(st.rig.s.h264_off, "the third broken stream turns H.264 off for the connection");
    let said = all(&lines, Level::INFO).split_off(infos);
    assert!(said.iter().any(|l| names_h264(l)), "info: H.264 off for the connection; info logged: {said:?}");
    for id in [A, B] {
        let (commits, _) = st.film(id, REGION, last + STEP).await;
        assert!(commits.iter().all(|c| h264s(c).is_empty()), "{id:?}: no H.264 after the third broken stream");
        assert!(commits[HOT - 10..].iter().all(|c| !jpegs(c).is_empty()), "{id:?}: its film goes JPEG after the third broken stream");
    }
}

/// Acceptance (10): `clear()` (another client takes over) puts back
/// `h264`, `h264_off`, `broken_streams` and `next_stream`: a client of
/// H.264 after one whose H.264 went off gets it.
#[tokio::test]
async fn takeover_resets_h264_off() {
    const A: SurfaceId = SurfaceId(6871);
    const B: SurfaceId = SurfaceId(6872);
    let (mut st, _, last) = hot(A, &h264_client()).await;
    let last = break_three(&mut st, A, last).await;
    assert!(st.rig.s.h264_off && st.rig.s.next_stream > 0, "the harness: H.264 off for the connection, streams numbered");
    st.rig.s.clear();
    let (tx, _rx) = mpsc::unbounded_channel();
    let fresh = Surfaces::new(tx);
    let s = &st.rig.s;
    assert_eq!(
        (s.h264, s.h264_off, s.broken_streams, s.next_stream),
        (fresh.h264, fresh.h264_off, fresh.broken_streams, fresh.next_stream),
        "clear() puts back h264, h264_off, broken_streams, next_stream"
    );
    st.rig.s.decodes(&h264_client());
    st.window(B, W, H);
    st.commit(B, WHOLE, last + STEP).await;
    let (v, _) = st.h264_flowing(B, REGION, last + STEP * 2).await;
    assert!(v.key && v.seq == 0, "the new client of H.264 gets its film as H.264, from a key: {v:?}");
}

const FA: SurfaceId = SurfaceId(6831);
const FB: SurfaceId = SurfaceId(6832);
const FC: SurfaceId = SurfaceId(6833);
const FD: SurfaceId = SurfaceId(6834);
static FA_FAILED: AtomicBool = AtomicBool::new(false);
static FB_FAILED: AtomicBool = AtomicBool::new(false);
static FC_FAILED: AtomicBool = AtomicBool::new(false);

/// The encoder of A does not open, B's errs and C's panics, each once; D's works.
fn faulty(id: SurfaceId, stage: H264Stage) -> Result<(), String> {
    record(id, stage)?;
    match (id, stage) {
        (FA, H264Stage::Open) if !FA_FAILED.swap(true, Ordering::SeqCst) => Err("the test's encoder did not open".into()),
        (FB, H264Stage::Encode) if !FB_FAILED.swap(true, Ordering::SeqCst) => Err("the test's encoder broke".into()),
        (FC, H264Stage::Encode) if !FC_FAILED.swap(true, Ordering::SeqCst) => panic!("the test's encoder panicked"),
        _ => Ok(()),
    }
}

fn failed(id: SurfaceId) -> bool {
    [(FA, &FA_FAILED), (FB, &FB_FAILED), (FC, &FC_FAILED)].iter().any(|(i, f)| *i == id && f.load(Ordering::SeqCst))
}

/// Acceptance (8): the encoder does not open (A), errs (B), panics (C) →
/// warn naming the window, the region of that commit without loss (the
/// copy bit for bit), no H.264 for the window for 30 s and its film JPEG
/// all that time; D's film goes H.264 meanwhile; after the 30 s the
/// window's film goes H.264 again, from a key.
#[tokio::test]
async fn encoder_failure_falls_back_to_jpeg_30s() {
    let (lines, _guard) = catch();
    let mut st = Stand::new(Some(&h264_client())).await;
    st.rig.s.h264_with(faulty);
    let t0 = st.rig.t0;
    let mut films: HashMap<SurfaceId, Vec<Vec<SurfaceUpdate>>> = HashMap::new();
    for id in [FA, FB, FC, FD] {
        st.window(id, W, H);
        st.commit(id, WHOLE, t0).await;
    }
    let mut last = t0;
    for k in 1..=HOT as u32 {
        last = t0 + STEP * k;
        for id in [FA, FB, FC, FD] {
            let before = failed(id);
            st.rig.noise(id, REGION);
            let c = st.commit(id, REGION, last).await;
            if !before && failed(id) {
                assert!(st.rig.exact(id), "{id:?}: the commit whose encoder failed goes without loss: the copy is the window");
                assert!(h264s(&c).is_empty(), "{id:?}: no H.264 in the commit whose encoder failed");
            }
            films.entry(id).or_default().push(c);
        }
    }
    assert!(films[&FD][HOT - 10..].iter().all(|c| h264s(c).len() == 1), "D's film goes H.264: a failed encoder is the window's alone");
    for id in [FA, FB, FC] {
        assert!(failed(id), "the harness: {id:?}'s encoder failed (the hook is given by h264_with)");
        let warned = about(&lines, Level::WARN, id);
        assert!(!warned.is_empty(), "a warn names {id:?} when its encoder fails; warns: {:?}", all(&lines, Level::WARN));
        let film = &films[&id];
        let at = film.iter().position(|c| h264s(c).is_empty() && !jpegs(c).is_empty());
        assert!(film.iter().skip_while(|c| !h264s(c).is_empty()).all(|c| h264s(c).is_empty()), "{id:?}: no H.264 after its encoder failed");
        assert!(film[HOT - 5..].iter().all(|c| !jpegs(c).is_empty()), "{id:?}: the region goes JPEG after the failure (first at {at:?})");
    }
    for (when, back) in [(Duration::from_secs(20), false), (jpeg::DETECTOR_OFF + Duration::from_millis(100), true)] {
        for id in [FA, FB, FC] {
            let (film, _) = st.film(id, REGION, last + when).await;
            let h = film.iter().flat_map(|c| h264s(c)).collect::<Vec<_>>();
            if back {
                assert!(h.first().is_some_and(|v| v.key) && film[HOT - 5..].iter().all(|c| h264s(c).len() == 1), "{id:?}: H.264 again after 30 s: {h:?}");
            } else {
                assert!(h.is_empty(), "{id:?}: {when:?} after the failure still no H.264: {h:?}");
                assert!(film[HOT - 10..].iter().all(|c| !jpegs(c).is_empty()), "{id:?}: {when:?} after the failure the film goes JPEG");
            }
        }
    }
}

/// Acceptance (1), (12): a region wider than 3840 (here 3904×64) goes
/// JPEG with no try of the encoder: no warn, one debug naming H.264 for
/// the region (not one a commit), H.264 not off.
#[tokio::test]
async fn huge_region_goes_jpeg_without_error() {
    const ID: SurfaceId = SurfaceId(6841);
    const BW: u32 = 3904;
    const FILM: Rect = Rect { x: 0, y: 0, w: BW, h: 64 };
    let (lines, _guard) = catch();
    let mut st = Stand::new(Some(&h264_client())).await;
    st.rig.s.h264_with(record);
    st.window(ID, BW, 128);
    let t0 = st.rig.t0;
    st.commit(ID, Rect::new(0, 0, BW, 128), t0).await;
    let (commits, _) = st.film(ID, FILM, t0 + STEP).await;
    assert!(commits.iter().all(|c| h264s(c).is_empty()), "no H.264 for a region of {BW}×64");
    assert!(commits[HOT - 10..].iter().all(|c| !jpegs(c).is_empty()), "the region too big for H.264 goes JPEG");
    assert!(stages(ID).is_empty(), "no H.264 encoder tried for it: {:?}", stages(ID));
    assert!(about(&lines, Level::WARN, ID).is_empty(), "no warn: {:?}", about(&lines, Level::WARN, ID));
    let said: Vec<String> = about(&lines, Level::DEBUG, ID).into_iter().filter(|l| names_h264(l)).collect();
    assert_eq!(said.len(), 1, "one debug naming H.264 for the region too big, not one a commit: {said:?}");
    assert!(!st.rig.s.h264_off, "a region too big turns nothing off");
}

/// Acceptance (2): the encoder is opened, encodes and is destroyed only
/// off the hub's thread (the thread of `commit`, `encoded`, `tick` and
/// `heard_client`, the test's): a film, the film moved (old encoder
/// destroyed, new opened), `Resend`, the window's new memory and
/// `clear()` with a stream open.
#[tokio::test]
async fn no_encoder_work_on_hub_thread() {
    const ID: SurfaceId = SurfaceId(6881);
    let hub = std::thread::current().id();
    let mut st = Stand::new(Some(&h264_client())).await;
    st.rig.s.h264_with(record);
    st.window(ID, W, H);
    let t0 = st.rig.t0;
    st.commit(ID, WHOLE, t0).await;
    let (_, last) = st.film(ID, REGION, t0 + STEP).await;
    let (_, last) = st.film_n(ID, MOVED, last + STEP, 2 * HOT).await;
    st.rig.s.heard_client(&surface::ToServer::Resend { id: ID });
    let (_, last) = st.h264_flowing(ID, MOVED, last + STEP).await;
    st.rig.window(ID, W, H);
    st.commit(ID, WHOLE, last + STEP).await;
    st.h264_flowing(ID, MOVED, last + STEP * 2).await;
    st.rig.s.clear();
    let drops = until_stages(ID, H264Stage::Drop, 4).await;
    let seen = stages(ID);
    let count = |stage| seen.iter().filter(|(s, _)| *s == stage).count();
    assert!(count(H264Stage::Open) >= 4 && count(H264Stage::Encode) >= 10, "the harness: encoders opened and encoding: {seen:?}");
    assert!(drops >= 4, "the encoders of the moved, the resent, the old memory's and the cleared stream destroyed: {seen:?}");
    let on_hub: Vec<H264Stage> = seen.iter().filter(|(_, t)| *t == hub).map(|(s, _)| *s).collect();
    assert!(on_hub.is_empty(), "stages of the encoder on the hub's thread: {on_hub:?}");
}
