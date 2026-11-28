// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T38c (3):
//! Settings' motion switch reaches the daemon in the program's frames
//! (`ToDaemon::Frame.motion`) and goes on to the client in `AppFrame.motion`:
//! with «Меньше движения» on NovaOS the Mac's copy of a list's scroller
//! moves as the server's does locally, no glide and no band.

use super::*;

/// Every part of the frame the client gets says one motion switch.
fn motion_of(frames: &[(AppFrame, i32)]) -> bool {
    let (first, _) = frames.first().expect("a frame to the client");
    for (part, _) in frames {
        assert_eq!(part.motion, first.motion, "the parts of frame {} say one motion switch", part.serial);
    }
    first.motion
}

/// The program drew with less motion: the frame to the client says so;
/// the next frame, drawn with motion again, says that; and the whole frame
/// of a `Resend` goes with the switch of the last frame the program sent.
#[test]
fn the_frame_goes_with_the_programs_motion_switch() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    app.motion = Some(false);
    let (seq, bytes) = app.frame(vec![text("Экран"), text("Звук")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let dos = scenes.commit(W, 5, seq, t);
    let frames = sent(&dos);
    assert!(!frames.is_empty(), "frame {seq} with its commit goes: {}", brief(&dos));
    assert!(!motion_of(&frames), "«Меньше движения»: the client's copies of the window's motions do not glide");
    mac.take_all(&frames);

    app.motion = Some(true);
    let (seq, bytes) = app.frame(vec![text("Экран"), text("Сеть")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 6, seq, t));
    assert!(motion_of(&frames), "switched back on: the next frame says things move");
    mac.take_all(&frames);

    app.motion = Some(false);
    let (seq, bytes) = app.frame(vec![text("Экран"), text("Обои")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    mac.take_all(&sent(&scenes.commit(W, 7, seq, t)));
    let frames = sent(&scenes.client(&ToServer::Resend { id: W }, t));
    assert!(!frames.is_empty() && is_whole(&frames[0].0), "Resend: whole");
    assert!(!motion_of(&frames), "the whole frame of a Resend goes with the switch the program said last");
}

/// Guard: a program before T38c says no switch; its frames go with things
/// moving, as before.
#[test]
fn an_older_programs_frame_says_things_move() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let (seq, bytes) = app.frame(vec![text("a")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let frames = sent(&scenes.commit(W, 5, seq, t));
    assert!(motion_of(&frames), "no switch said: things move");
}
