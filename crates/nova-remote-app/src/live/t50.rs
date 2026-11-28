// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T50: the pixels of other programs' windows are told
//! `Presented` once per frame of the Mac, for the last commit applied,
//! and the client's log says how evenly the frames come.
//!
//! (2) Every commit that came is applied, the window shows the last on the
//! next frame of the Mac, and `Presented` goes for that one only, when the
//! frame is on the glass ([`Live::shown`]), not as each commit arrives:
//! the server counts one `Presented` per frame of the Mac (its pace).
//! A window no frame of the screen places (minimized, on another desktop)
//! is still told: else its program waits for a frame callback forever.
//!
//! (3) `METRIC fps=… inflight=… bytes=… jitter=… past_reach=…` in the
//! client's log, now and then, not on every frame; `jitter` is the spread
//! of the intervals between frames shown, by the clock the window passes.
//!
//! The window is driven as `app.rs` drives it: the connection's news
//! through [`Live::news`], then one frame of the window ([`draw`], at
//! `now`), then the frame on the glass ([`Live::shown`]).

use super::testkit::*;
use super::*;
use crate::windows::Upload;
use nova_remote_protocol::surface::{Rect, SurfaceId};

const A: SurfaceId = SurfaceId(5);
const B: SurfaceId = SurfaceId(6);
const PX: (u32, u32) = (64, 48);

/// Commit `serial` of window `id`, whole, all `byte`.
fn commit(id: SurfaceId, serial: u64, byte: u8) -> FromNet {
    let upload = Upload { moves: vec![], rects: vec![(Rect::new(0, 0, PX.0, PX.1), vec![byte; (PX.0 * PX.1 * 4) as usize])] };
    FromNet::Committed { id, serial, upload }
}

/// The `Presented` told since last asked, in the order they went.
fn presented(rx: &mut tokio::sync::mpsc::UnboundedReceiver<ToNet>) -> Vec<(SurfaceId, u64)> {
    sent(rx)
        .into_iter()
        .filter_map(|m| match m {
            ToNet::Surface(surface::ToServer::Presented { id, serial }) => Some((id, serial)),
            _ => None,
        })
        .collect()
}

/// One frame of the Mac at `now`: drawn, then on the glass.
fn frame_of_the_mac(live: &mut Live, now: Instant) {
    draw(live, now);
    live.shown();
}

/// Acceptance T50 (2), without a GPU: commits 1, 2, 3 of A and 1 of B in
/// one frame of the Mac; none is told as it comes, the frame on the glass
/// tells A's 3 and B's 1, and the next frame without a new commit tells
/// nothing. Neither window is in a frame of the screen: it is told anyway.
#[test]
fn applies_all_presents_last() {
    let t0 = Instant::now();
    let (mut live, mut rx) = wired();
    welcomed(&mut live, Offers::default(), t0);
    let _ = sent(&mut rx);

    for (id, serial) in [(A, 1), (A, 2), (B, 1), (A, 3)] {
        // A commit asks for a frame of the window: else none comes, and
        // `Presented` never goes.
        assert!(hear(&mut live, commit(id, serial, serial as u8), None, t0), "commit {serial} of {id:?} asks for a frame");
    }
    let early = presented(&mut rx);
    assert!(early.is_empty(), "{early:?}: nothing told before the frame is on the glass: one Presented per frame of the Mac, not per commit");

    frame_of_the_mac(&mut live, t0 + ms(16));
    let mut told = presented(&mut rx);
    told.sort_unstable_by_key(|&(id, serial)| (id.0, serial));
    assert_eq!(told, [(A, 3), (B, 1)], "each window told once, for the last commit it applied");

    frame_of_the_mac(&mut live, t0 + ms(33));
    assert_eq!(presented(&mut rx), Vec::<(SurfaceId, u64)>::new(), "no new commit: nothing told again");

    // A commit between two frames of the Mac: told on the next one.
    hear(&mut live, commit(A, 4, 4), None, t0 + ms(40));
    assert_eq!(presented(&mut rx), Vec::<(SurfaceId, u64)>::new(), "commit 4 is not told as it comes");
    frame_of_the_mac(&mut live, t0 + ms(50));
    assert_eq!(presented(&mut rx), [(A, 4)], "commit 4 told on the next frame of the Mac");
}

/// Acceptance T50 (2) with a GPU: both commits of one frame of the Mac go
/// into the window's texture (the last applied is the window's copy), and
/// only the last is told.
#[test]
fn applies_all_presents_last_on_the_gpu() {
    let Some((device, queue)) = nova_render_wgpu::offscreen::for_test() else {
        return;
    };
    let gpu = Some((&device, &queue));
    let t0 = Instant::now();
    let (mut live, mut rx) = wired();
    welcomed(&mut live, Offers::default(), t0);
    hear(&mut live, FromNet::Size { id: A, width: PX.0, height: PX.1, scale: 1.0 }, gpu, t0);
    let _ = sent(&mut rx);

    hear(&mut live, commit(A, 1, 0x40), gpu, t0);
    hear(&mut live, commit(A, 2, 0x80), gpu, t0);
    assert_eq!(live.windows.copy(A), Some(2), "both commits applied, the last is the window's");
    assert_eq!(presented(&mut rx), Vec::<(SurfaceId, u64)>::new(), "nothing told before the frame is on the glass");
    frame_of_the_mac(&mut live, t0 + ms(16));
    assert_eq!(presented(&mut rx), [(A, 2)], "commit 2 told, commit 1 not");
}

// ---- METRIC ----

/// The numbers of the `METRIC` lines logged: each line's `key=value`
/// pairs, the value as its leading number (`16.7`, `16.7ms` → 16.7).
fn metrics(lines: &[(tracing::Level, String)]) -> Vec<Vec<(String, f64)>> {
    lines
        .iter()
        .filter(|(_, text)| text.contains("METRIC"))
        .map(|(_, text)| {
            text.split(|c: char| c.is_whitespace() || c == ',' || c == '"')
                .filter_map(|word| word.split_once('='))
                .filter_map(|(k, v)| {
                    let n: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect();
                    n.parse().ok().map(|n| (k.to_owned(), n))
                })
                .collect()
        })
        .collect()
}

fn value(line: &[(String, f64)], key: &str) -> Option<f64> {
    line.iter().find(|(k, _)| k == key).map(|&(_, v)| v)
}

/// Two seconds of window A at intervals `gaps` (ms, cycled): a commit,
/// then a frame of the Mac at that time. The lines logged.
fn two_seconds(gaps: &[f64]) -> Vec<(tracing::Level, String)> {
    let t0 = Instant::now();
    let (mut live, _rx) = wired();
    welcomed(&mut live, Offers::default(), t0);
    let ((), lines) = logged(|| {
        let mut at = 0.0;
        let mut serial = 0;
        for gap in gaps.iter().cycle() {
            at += gap;
            if at > 2_000.0 {
                break;
            }
            serial += 1;
            let now = t0 + Duration::from_secs_f64(at / 1000.0);
            hear(&mut live, commit(A, serial, serial as u8), None, now);
            frame_of_the_mac(&mut live, now);
        }
    });
    lines
}

/// Acceptance T50 (3): 2 s of frames every 16.7 ms by the clock passed
/// (the test runs in no time: a metric by `Instant::now()` says nothing):
/// one to three `METRIC` lines, each with all five numbers, fps about 60.
#[test]
fn metric_now_and_then_with_all_its_numbers() {
    let lines = two_seconds(&[1000.0 / 60.0]);
    let metrics = metrics(&lines);
    assert!((1..=3).contains(&metrics.len()), "2 s of frames: {} METRIC lines, want one every second or so, not one per frame", metrics.len());
    for line in &metrics {
        for key in ["fps", "inflight", "bytes", "jitter", "past_reach"] {
            assert!(value(line, key).is_some(), "a METRIC line names {key}=…: {line:?}");
        }
        let fps = value(line, "fps").unwrap();
        assert!((50.0..=70.0).contains(&fps), "frames every 16.7 ms by the clock passed: fps {fps}, want about 60");
    }
}

/// Acceptance T50 (3): frames at 5 and 28 ms in turn (about 60 a second)
/// spread more than frames every 16.7 ms: `jitter` says so.
#[test]
fn metric_jitter_grows_with_uneven_frames() {
    let even = metrics(&two_seconds(&[1000.0 / 60.0]));
    let uneven = metrics(&two_seconds(&[5.0, 28.0]));
    let jitter = |m: &[Vec<(String, f64)>]| m.last().and_then(|line| value(line, "jitter"));
    let (Some(even), Some(uneven)) = (jitter(&even), jitter(&uneven)) else {
        panic!("both runs log METRIC with jitter: even {even:?}, uneven {uneven:?}");
    };
    assert!(uneven > even, "frames at 5/28 ms spread more than at 16.7 ms: jitter {uneven} not above {even}");
}

// ---- T50b: METRIC counts what went on the glass, window by window ----

/// T50b: a calm desk, a frame by an event now and then (the mouse moved),
/// window A's program commits rarely and unevenly: its frames are the
/// only ones that carry a frame of a program, each between empty frames.
/// No interval between two frames that both went on the glass with a
/// frame of a program: `jitter` stays under a frame, not hundreds of ms.
#[test]
fn metric_jitter_ignores_empty_frames_of_a_calm_desk() {
    let t0 = Instant::now();
    let (mut live, _rx) = wired();
    welcomed(&mut live, Offers::default(), t0);
    let ((), lines) = logged(|| {
        // (ms, commit?): commits 400–900 ms apart, empty frames between.
        let script = [
            (37, false), (120, true), (260, false), (700, false), (820, true), (1_010, false),
            (1_300, true), (1_333, false), (1_900, false), (2_200, true), (2_250, false),
            (2_700, false), (3_100, true), (3_400, false), (3_950, false), (4_000, true),
        ];
        let mut serial = 0;
        for (at, commits) in script {
            let now = t0 + ms(at);
            if commits {
                serial += 1;
                hear(&mut live, commit(A, serial, serial as u8), None, now);
            }
            frame_of_the_mac(&mut live, now);
        }
    });
    for line in metrics(&lines) {
        let jitter = value(&line, "jitter").unwrap_or_default();
        assert!(jitter < 1000.0 / 60.0, "a calm desk, empty frames by events between rare commits: jitter {jitter} ms, want under a frame ({line:?})");
    }
}

/// T50b: window A moves evenly at 60 a second, then hides for half a
/// second (its program still commits, unevenly, and each frame is drawn
/// with nothing on the glass: [`Live::unseen`]), then shows again. Hidden
/// frames are not intervals, nor is the one from before the window hid
/// to after it showed: `jitter` stays as low as with no hiding at all.
/// Hidden, each commit is still told `Presented`: else its program waits.
#[test]
fn metric_jitter_ignores_frames_of_a_hidden_window() {
    let even = metrics(&two_seconds(&[1000.0 / 60.0]));
    let calm = even.iter().filter_map(|line| value(line, "jitter")).fold(0.0, f64::max);

    let t0 = Instant::now();
    let (mut live, mut rx) = wired();
    welcomed(&mut live, Offers::default(), t0);
    let _ = sent(&mut rx);
    let (hidden_told, lines) = logged(|| {
        let mut serial = 0;
        let mut frame = |live: &mut Live, at: f64, seen: bool| {
            serial += 1;
            let now = t0 + Duration::from_secs_f64(at / 1000.0);
            hear(live, commit(A, serial, serial as u8), None, now);
            draw(live, now);
            if seen { live.shown() } else { live.unseen() }
            serial
        };
        let mut at = 0.0;
        while at < 700.0 {
            at += 1000.0 / 60.0;
            frame(&mut live, at, true);
        }
        let _ = sent(&mut rx);
        let mut told = vec![];
        for gap in [5.0, 28.0].iter().cycle() {
            at += gap;
            if at > 1_200.0 {
                break;
            }
            let serial = frame(&mut live, at, false);
            told.push((serial, presented(&mut rx)));
        }
        while at < 3_200.0 {
            at += 1000.0 / 60.0;
            frame(&mut live, at, true);
        }
        told
    });
    for (serial, told) in &hidden_told {
        assert_eq!(told, &[(A, *serial)], "hidden, commit {serial} is still told Presented: else its program waits for a frame callback");
    }
    let metrics = metrics(&lines);
    assert!(!metrics.is_empty(), "3 s of frames, most of them on the glass: METRIC logged");
    for line in &metrics {
        let jitter = value(line, "jitter").unwrap_or_default();
        let why = "frames of a hidden window, and the gap across the hiding, are not intervals";
        assert!(jitter <= calm + 1.0, "{why}: jitter {jitter} ms, even frames give {calm} ({line:?})");
    }
}

/// Frames of the Mac every 16.7 ms for 2 s; on each, `per_frame` commits
/// come first (window by window, in that order). The `inflight` logged.
fn inflight(per_frame: &[SurfaceId]) -> Vec<f64> {
    let t0 = Instant::now();
    let (mut live, _rx) = wired();
    welcomed(&mut live, Offers::default(), t0);
    let ((), lines) = logged(|| {
        let mut serial = 0;
        let mut at = 0.0;
        while at < 2_000.0 {
            at += 1000.0 / 60.0;
            let now = t0 + Duration::from_secs_f64(at / 1000.0);
            for &id in per_frame {
                serial += 1;
                hear(&mut live, commit(id, serial, serial as u8), None, now);
            }
            frame_of_the_mac(&mut live, now);
        }
    });
    metrics(&lines).iter().filter_map(|line| value(line, "inflight")).collect()
}

/// T50b: two windows that move together, a commit each per frame of the
/// Mac: neither outran the Mac, `inflight` is 1, not 2.
#[test]
fn metric_inflight_is_per_window_two_windows_together() {
    let got = inflight(&[A, B]);
    assert!(!got.is_empty(), "2 s of frames: METRIC logged with inflight");
    assert!(got.iter().all(|&n| n == 1.0), "A and B a commit each per frame: inflight {got:?}, want 1 (the most of one window), not the sum");
}

/// T50b: window A commits twice per frame of the Mac, B once: A outran
/// the Mac by one, `inflight` is 2 (the most of one window), not 3.
#[test]
fn metric_inflight_is_the_most_of_one_window() {
    let got = inflight(&[A, B, A]);
    assert!(!got.is_empty(), "2 s of frames: METRIC logged with inflight");
    assert!(got.iter().all(|&n| n == 2.0), "A twice and B once per frame: inflight {got:?}, want 2 (A's), not 3");
}
