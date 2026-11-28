// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T44c: a
//! scene window's size in points and its scale come from its program's
//! frames, not from the compositor's `Surface` (which says the buffer's
//! pixels at scale 1 for `nova-app`, drawn at the real resolution); a new
//! size reaches the client with no new `Surface`; the bytes of the frames
//! that wait for their commits are bounded.

use super::*;

/// The window of 800×600 points at 2 as the real compositor describes it:
/// `nova-app` draws its buffer at the real resolution (`wp_viewport`) and
/// leaves `buffer_scale` at 1, so `Surface` says 1600×1200 at 1.
fn described(scenes: &mut Scenes) {
    scenes.size(W, 1600, 1200, 1.0);
}

/// Window `W`, described as the real compositor does, with its program
/// saying 800×600 points at 2.
fn retina(scenes: &mut Scenes, blobs: &mut Blobs, now: Instant) -> Program {
    described(scenes);
    let mut app = welcomed(scenes, blobs, W, now);
    (app.size, app.scale) = (Some((800.0, 600.0)), Some(2.0));
    app
}

/// Every part of the frame the client gets goes with one size and scale.
fn size_of(frames: &[(AppFrame, i32)]) -> ((f32, f32), f64) {
    let (first, _) = frames.first().expect("a frame to the client");
    for (part, _) in frames {
        assert_eq!((part.size, part.scale), (first.size, first.scale), "the parts of frame {} go with one size and scale", part.serial);
    }
    (first.size, first.scale)
}

// ---- (2) the size and scale of the program's frame, not of `Surface` ----

#[test]
fn the_frame_goes_with_the_programs_size_and_scale() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = retina(&mut scenes, &mut blobs, t);
    let (seq, bytes) = app.frame(vec![text("Документы"), text("Загрузки")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let dos = scenes.commit(W, 5, seq, t);
    let frames = sent(&dos);
    assert!(!frames.is_empty(), "frame {seq} with its commit goes: {}", brief(&dos));
    let (size, scale) = size_of(&frames);
    assert_eq!(size, (800.0, 600.0), "the window in points as its program laid it out, not the buffer's 1600×1200 of Surface");
    assert_eq!(scale, 2.0, "the program's scale: the Mac draws 2 pixels a point, not 1");
}

/// Guard: a program before T44c says neither; its frames go with what the
/// compositor's `Surface` said, as before.
#[test]
fn an_older_programs_frame_goes_with_the_surfaces_size() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    scenes.size(W, 1600, 1200, 2.0);
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let (seq, bytes) = app.frame(vec![text("a")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 5, seq, t));
    assert_eq!(size_of(&frames), ((800.0, 600.0), 2.0), "Surface's pixels over its scale");
}

// ---- (3) a new size without a new `Surface` ----

/// While a window is a scene the compositor copies none of its pixels, so
/// no new `Surface` comes when it is resized: the program's next frame
/// brings the new size, and a new scale (the window on another screen).
/// A `Surface` that comes meanwhile (the buffer's pixels at 1 again) does
/// not take the program's place, and a `Resend` goes with the last size.
#[test]
fn a_new_size_reaches_the_client_without_a_surface() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = retina(&mut scenes, &mut blobs, t);
    let mut mac = Mac::default();
    let (seq, bytes) = app.frame(vec![text("a"), text("b")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 5, seq, t));
    assert_eq!(size_of(&frames), ((800.0, 600.0), 2.0));
    mac.take_all(&frames);

    // An edge dragged on the Mac: 1000×700 points, no Surface.
    app.size = Some((1000.0, 700.0));
    let (seq, bytes) = app.frame(vec![text("a"), text("c")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let dos = scenes.commit(W, 6, seq, t);
    let frames = sent(&dos);
    assert!(frames.len() == 1 && !is_whole(&frames[0].0), "the next frame, a delta: {}", brief(&dos));
    assert_eq!(size_of(&frames), ((1000.0, 700.0), 2.0), "the new size reaches the client with no new Surface");
    mac.take_all(&frames);

    // The window on a screen of 1, and a Surface of the buffer meanwhile.
    scenes.size(W, 2000, 1400, 1.0);
    app.scale = Some(1.0);
    let (seq, bytes) = app.frame(vec![text("a"), text("d")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 7, seq, t));
    assert_eq!(size_of(&frames), ((1000.0, 700.0), 1.0), "the program's size and new scale, not the Surface's 2000×1400");
    mac.take_all(&frames);

    let frames = sent(&scenes.client(&ToServer::Resend { id: W }, t));
    assert!(!frames.is_empty() && is_whole(&frames[0].0), "Resend: whole");
    assert_eq!(size_of(&frames), ((1000.0, 700.0), 1.0), "the whole frame of a Resend goes with the last size and scale the program said");
}

// ---- (4) the bytes of the frames that wait for their commits ----

/// A list of `n` texts of about 50 KB (under `apps::MAX_STRING`), every
/// one new for each `mark`: a frame of it changes the whole list.
fn heavy(mark: u32, n: usize) -> Vec<Piece> {
    (0..n).map(|k| text(&format!("{mark}:{k:04} {}", "x".repeat(50_000)))).collect()
}

/// 10 MB of list a frame: under `wire::MAX_FRAME` and `apps::MAX_LIST_BYTES`.
const HEAVY: usize = 200;

/// A program that sends 50 MB of frames without their commits, far fewer
/// than [`MAX_WAITING`] of them: past [`MAX_WAITING_BYTES`] the oldest are
/// taken as dropped (into the daemon's copy), and the daemon warns of it,
/// naming the bound. The oldest frame's commit then sends nothing; the
/// newest one's sends it whole (the client never got the ones before),
/// and the client's list is the program's.
#[test]
fn waiting_frames_are_bounded_in_bytes() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    let (seq, bytes) = app.frame(vec![text("a")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    mac.take_all(&sent(&scenes.commit(W, 1, seq, t)));

    let mut seqs = Vec::new();
    let mut total = 0;
    let (_, lines) = logged(|| {
        for mark in 1..=5 {
            let (seq, bytes) = app.frame(heavy(mark, HEAVY), None);
            assert!(bytes.len() < wire::MAX_FRAME, "the test's frame fits one message: {}", bytes.len());
            total += bytes.len();
            seqs.push(seq);
            let dos = scenes.heard(W, &bytes, None, &mut blobs, t);
            assert!(sent(&dos).is_empty() && !told(&dos).contains(&(W, ToApp::Gone)), "frame {seq} waits for its commit: {}", brief(&dos));
        }
    });
    assert!(total > MAX_WAITING_BYTES + (10 << 20) && seqs.len() < MAX_WAITING, "the test's own check: {total} bytes in {} frames", seqs.len());

    let dos = scenes.commit(W, 2, seqs[0], t);
    assert!(
        sent(&dos).is_empty(),
        "frame {} waited under {total} bytes of frames, over {MAX_WAITING_BYTES}: taken as dropped, its commit sends nothing; got {}",
        seqs[0],
        brief(&dos)
    );
    let warned: Vec<&String> = lines.iter().filter(|(level, _)| *level == Level::WARN).map(|(_, line)| line).collect();
    assert!(
        warned.iter().any(|line| line.contains(&MAX_WAITING_BYTES.to_string())),
        "a warning says the frames waited over the bound of {MAX_WAITING_BYTES} bytes: {warned:#?}"
    );

    let last = seqs[seqs.len() - 1];
    let dos = scenes.commit(W, 6, last, t);
    let frames = sent(&dos);
    assert!(!frames.is_empty() && frames.iter().all(|(f, _)| f.serial == 6), "the newest frame {last} waited within the bound: it goes, got {}", brief(&dos));
    assert!(is_whole(&frames[0].0), "whole: the client never got the frames before it");
    mac.take_all(&frames);
    assert_eq!(mac.list, app.known(), "the client's list is the program's");
}

/// Guard: frames under the bound wait for their commits as before, and the
/// oldest one's commit sends it, a delta.
#[test]
fn frames_under_the_byte_bound_wait() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    let (seq, bytes) = app.frame(vec![text("a")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    mac.take_all(&sent(&scenes.commit(W, 1, seq, t)));

    let (a, bytes_a) = app.frame(heavy(1, HEAVY), None);
    let after_a = app.known();
    let (b, bytes_b) = app.frame(heavy(2, HEAVY), None);
    assert!(bytes_a.len() + bytes_b.len() < MAX_WAITING_BYTES * 2 / 3, "the test's own check: well under the bound");
    assert!(sent(&scenes.heard(W, &bytes_a, None, &mut blobs, t)).is_empty());
    assert!(sent(&scenes.heard(W, &bytes_b, None, &mut blobs, t)).is_empty());
    let dos = scenes.commit(W, 2, a, t);
    let frames = sent(&dos);
    assert!(!frames.is_empty() && frames.iter().all(|(f, _)| f.serial == 2 && !is_whole(f)), "frame {a} goes with its commit, a delta: {}", brief(&dos));
    mac.take_all(&frames);
    assert_eq!(mac.list, after_a);
    let frames = sent(&scenes.commit(W, 3, b, t));
    mac.take_all(&frames);
    assert_eq!(mac.list, app.known());
}

// ---- T44f: the daemon checks the size and scale a program says ----
//
// T44f: the
// daemon is of the trusted base, a program is not. A size or a scale out
// of bounds goes as if the program had not said it (the `Surface`'s stand
// for a window that had no other), with one warning, and the frame is not
// lost. The bounds: each side of the size finite, over 0 and at most
// `MAX_SIDE` points (16384, the widest bitmap the daemon takes,
// `nova_remote_feed::app`); the scale finite, 0.25 to 8 (a Mac's screens
// are at 1 or 2, 3 at most; 8 leaves room, 0.25 is a window drawn at a
// quarter of a pixel a point).

/// The compositor's `Surface` of window `W`: 1400×1000 pixels at 2.
const SURFACE: ((f32, f32), f64) = ((700.0, 500.0), 2.0);

/// What one frame's program says: its size and its scale.
type Said = (Option<(f32, f32)>, Option<f64>);

/// The size and scale of the first part (no comparing: a NaN is not
/// equal to itself).
fn stand_of(frames: &[(AppFrame, i32)]) -> ((f32, f32), f64) {
    let (first, _) = frames.first().expect("a frame to the client");
    (first.size, first.scale)
}

type Stand = ((f32, f32), f64);

/// Window `W`, of [`SURFACE`], whose program says each of `says` with a
/// frame, every one committed: the size and scale each frame reaches the
/// client with, and the warnings logged meanwhile. Every frame must go
/// and the scene must go on.
fn says(says: &[Said]) -> (Vec<Stand>, Vec<String>) {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    scenes.size(W, 1400, 1000, 2.0);
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    let (got, lines) = logged(|| {
        let mut got = Vec::new();
        for (n, &(size, scale)) in says.iter().enumerate() {
            (app.size, app.scale) = (size, scale);
            let (seq, bytes) = app.frame(vec![text("a"), text(&format!("frame {n}"))], None);
            let dos = scenes.heard(W, &bytes, None, &mut blobs, t);
            assert!(!told(&dos).contains(&(W, ToApp::Gone)), "frame {seq} saying {size:?} at {scale:?}: the scene goes on: {}", brief(&dos));
            let dos = scenes.commit(W, 10 + n as u64, seq, t);
            let frames = sent(&dos);
            assert!(!frames.is_empty(), "frame {seq} saying {size:?} at {scale:?} is not lost: it goes with its commit: {}", brief(&dos));
            got.push(stand_of(&frames));
            mac.take_all(&frames);
            assert_eq!(mac.list, app.known(), "frame {seq} saying {size:?} at {scale:?}: the client's list is the program's");
        }
        got
    });
    let warned = lines.into_iter().filter(|(level, _)| *level == Level::WARN).map(|(_, line)| line).collect();
    (got, warned)
}

/// A size out of bounds, the scale not said: the frame goes with the
/// `Surface`'s size and scale, and one warning names the window.
#[test]
fn a_size_out_of_bounds_goes_as_if_unsaid() {
    let bad = [
        (f32::NAN, 600.0),
        (800.0, f32::NAN),
        (f32::INFINITY, 600.0),
        (800.0, f32::NEG_INFINITY),
        (0.0, 600.0),
        (800.0, 0.0),
        (-800.0, 600.0),
        (800.0, -600.0),
        (16385.0, 600.0),
        (800.0, 16385.0),
        (f32::MAX, f32::MAX),
    ];
    for size in bad {
        let (got, warned) = says(&[(Some(size), None)]);
        assert_eq!(got, vec![SURFACE], "a size of {size:?}: as if the program had not said it, the Surface's");
        assert!(warned.len() == 1 && warned[0].contains(&W.0.to_string()), "a size of {size:?}: one warning naming window {}: {warned:#?}", W.0);
    }
}

/// A scale out of bounds, the size not said: the frame goes with the
/// `Surface`'s size and scale, and one warning names the window.
#[test]
fn a_scale_out_of_bounds_goes_as_if_unsaid() {
    let bad = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -2.0, 0.2, 8.5, 1e300];
    for scale in bad {
        let (got, warned) = says(&[(None, Some(scale))]);
        assert_eq!(got, vec![SURFACE], "a scale of {scale:?}: as if the program had not said it, the Surface's");
        assert!(warned.len() == 1 && warned[0].contains(&W.0.to_string()), "a scale of {scale:?}: one warning naming window {}: {warned:#?}", W.0);
    }
}

/// A program that says a bad size with every frame (60 a second) does not
/// fill the log: one warning for the window, and every frame goes.
#[test]
fn a_bad_size_said_again_warns_once() {
    let bad: Said = (Some((f32::NAN, f32::NAN)), None);
    let (got, warned) = says(&[bad; 5]);
    assert_eq!(got, vec![SURFACE; 5], "five frames of a bad size: each goes with the Surface's");
    assert_eq!(warned.len(), 1, "one warning for the window, not one a frame: {warned:#?}");
}

/// After good ones, a bad size or scale goes exactly as the field not said
/// would: the frames reach the client as those of a program that left
/// the field out.
#[test]
fn a_bad_value_after_good_ones_goes_as_unsaid() {
    let good = Some((900.0, 650.0));
    let bad = [(good, Some(1.5)), (Some((f32::NAN, 650.0)), Some(1.5)), (good, Some(f64::INFINITY)), (Some((-1.0, -1.0)), Some(0.0))];
    let unsaid = [(good, Some(1.5)), (None, Some(1.5)), (good, None), (None, None)];
    let (got, warned) = says(&bad);
    let (want, quiet) = says(&unsaid);
    assert!(quiet.is_empty(), "the test's own check: nothing to warn of: {quiet:#?}");
    assert_eq!(got, want, "a bad value goes as the field not said");
    assert!(!warned.is_empty(), "a warning of the bad values");
}

/// Guard: sizes and scales within the bounds, at their edges too, go as
/// the program said them, with no warning.
#[test]
fn sound_sizes_and_scales_go_as_said() {
    let sound = [((800.0, 600.0), 2.0), ((1000.5, 700.25), 1.5), ((16384.0, 16384.0), 8.0), ((1.0, 1.0), 0.25), ((0.5, 0.5), 1.0)];
    for (size, scale) in sound {
        let (got, warned) = says(&[(Some(size), Some(scale))]);
        assert_eq!(got, vec![(size, scale)], "{size:?} at {scale}: within the bounds, as the program said");
        assert!(warned.is_empty(), "{size:?} at {scale}: nothing to warn of: {warned:#?}");
    }
}
