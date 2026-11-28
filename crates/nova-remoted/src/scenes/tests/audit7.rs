// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Audit 7: a program's hint
//! of a motion under way (`Turn`, `Wave`: `ago_ms`, how far in it was when
//! the program drew it) re-sent later from the daemon's copy, whole (a
//! `Resend`, a frame the client never got), is told how much further the
//! motion went since its frame came, in motion time (`nova_anim::clock`).
//! Else a client that does not know the event yet (after its `Resync`)
//! plays the transition that much behind NovaOS. A delta with the
//! program's own hints goes as the program said them; nothing more goes
//! for time alone; each re-send counts from when the frame came, once.
//!
//! The clock is the tests' own (`Instant`s passed in): nothing waits.

use super::*;
use nova_anim::clock::span;

fn turn(event: u32, ago_ms: u32) -> HintW {
    HintW::Turn { event, ago_ms, page: (0, 2), area: RECT, side: 1.0, leaving: Vec::new() }
}

/// The `ago_ms` of the `Turn` among `hints`.
fn turn_ago(hints: &Option<Vec<Lenient<Hint>>>) -> Option<(u32, u32)> {
    hints.as_ref()?.iter().find_map(|h| match h {
        Lenient::Known(Hint::Turn { event, ago_ms, .. }) => Some((*event, *ago_ms)),
        _ => None,
    })
}

fn millis(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

#[test]
fn audit7_a_resent_turn_is_told_the_time_since_its_frame_came() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    let h = hints(&[scroll("files", (0, 2)), turn(3, 16)]);
    let (seq, bytes) = app.frame(vec![text("a"), text("b")], Some(h));
    scenes.heard(W, &bytes, None, &mut blobs, t);
    let first = sent(&scenes.commit(W, 5, seq, t + ms(20)));
    mac.take_all(&first);
    assert_eq!(turn_ago(&mac.hints), Some((3, 16 + millis(span(ms(20))))), "the first frame goes whole from the copy: its turn 20 ms further, the wait for its commit");

    // Nothing goes for time alone.
    let idle = scenes.tick(t + ms(200));
    assert!(sent(&idle).is_empty(), "no frame for time passing: {}", brief(&idle));

    // The client lost its copy (its Resync): the daemon's, 400 ms after the frame came.
    let frames = sent(&scenes.client(&ToServer::Resend { id: W }, t + ms(400)));
    let mut fresh = Mac::default();
    fresh.take_all(&frames);
    assert_eq!(turn_ago(&fresh.hints), Some((3, 16 + millis(span(ms(400))))), "16 ms in when drawn, 400 ms since: as far in as NovaOS's");
    let scroll = fresh.hints.as_ref().and_then(|h| h.iter().find(|h| matches!(h, Lenient::Known(Hint::Scroll { .. }))).cloned());
    assert!(matches!(scroll, Some(Lenient::Known(Hint::Scroll { .. }))), "the other hints go as they were: {:?}", fresh.hints);

    // Again later: counted from the frame's coming, not from the last re-send.
    let frames = sent(&scenes.client(&ToServer::Resend { id: W }, t + ms(800)));
    let mut again = Mac::default();
    again.take_all(&frames);
    assert_eq!(turn_ago(&again.hints), Some((3, 16 + millis(span(ms(800))))), "800 ms since the frame came, once");
}

#[test]
fn audit7_a_delta_goes_with_the_programs_own_ago() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    let (seq, bytes) = app.frame(vec![text("a")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t);
    mac.take_all(&sent(&scenes.commit(W, 5, seq, t)));
    let (seq, bytes) = app.frame(vec![text("a"), text("b")], Some(hints(&[turn(4, 0)])));
    scenes.heard(W, &bytes, None, &mut blobs, t + ms(100));
    let frames = sent(&scenes.commit(W, 6, seq, t + ms(110)));
    assert!(frames.len() == 1 && !is_whole(&frames[0].0));
    mac.take_all(&frames);
    assert_eq!(turn_ago(&mac.hints), Some((4, 0)), "a delta in step: the program's hints as they came");
}

#[test]
fn audit7_a_whole_frame_after_one_dropped_counts_from_the_hints_frame() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    let mut app = welcomed(&mut scenes, &mut blobs, W, t);
    let mut mac = Mac::default();
    let (seq, bytes) = app.frame(vec![text("a")], Some(hints(&[turn(7, 30)])));
    scenes.heard(W, &bytes, None, &mut blobs, t);
    mac.take_all(&sent(&scenes.commit(W, 10, seq, t)));
    // A frame with no hints, its commit never comes; the next goes whole
    // with the turn the program said 300 ms before.
    let (_, bytes) = app.frame(vec![text("a"), text("b")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t + ms(200));
    let (seq, bytes) = app.frame(vec![text("a"), text("c")], None);
    scenes.heard(W, &bytes, None, &mut blobs, t + ms(250));
    let frames = sent(&scenes.commit(W, 11, seq, t + ms(300)));
    assert!(!frames.is_empty() && is_whole(&frames[0].0), "whole after a frame the client never got");
    mac.take_all(&frames);
    assert_eq!(turn_ago(&mac.hints), Some((7, 30 + millis(span(ms(300))))), "counted from the frame that said the turn, not the later ones");
}

#[test]
fn audit7_aged_moves_only_the_motions_and_never_overflows() {
    let cells = Vec::new();
    let hints = vec![
        Lenient::Known(Hint::Wave { event: 1, ago_ms: 5, cells }),
        Lenient::Known(Hint::Turn { event: 2, ago_ms: u32::MAX - 1, page: (0, 1), area: nova_anim::RectF::new(0.0, 0.0, 1.0, 1.0), side: 1.0, leaving: Vec::new() }),
        Lenient::Unknown,
    ];
    let out = aged(hints, ms(100));
    assert!(matches!(out[0], Lenient::Known(Hint::Wave { event: 1, ago_ms, .. }) if ago_ms == 5 + millis(span(ms(100)))), "{out:?}");
    assert!(matches!(out[1], Lenient::Known(Hint::Turn { event: 2, ago_ms: u32::MAX, .. })), "{out:?}");
    assert!(matches!(out[2], Lenient::Unknown), "{out:?}");
}
