// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T50: the daemon, the producer of a window's pixels on the
//! wire, puts the commit's time in each of its `SurfaceUpdate`s (`at_us`,
//! microseconds of its clock): the client measures how evenly frames come
//! by the producer's times, not by when the network delivered them.
//!
//! The time is the commit's, taken as `Commit` comes from the compositor,
//! and travels with the encoded commit (`Done`) back from its thread: a
//! stamp put on the updates only as they go to the client is not on
//! `Done`, and this test stays red for it. The epoch of the clock is the
//! daemon's own; only the microseconds between commits are checked.

use super::*;
use nova_remote_feed::Mirror;
use std::time::Duration;
use tokio::sync::mpsc;

const ID: SurfaceId = SurfaceId(4242);
const W: u32 = 64;
const H: u32 = 48;

/// Commit `serial` of [`ID`], whole, encoded: its updates, its memory and
/// encoder given back.
async fn encoded(s: &mut Surfaces, rx: &mut mpsc::UnboundedReceiver<Event>, serial: u64) -> Vec<SurfaceUpdate> {
    let damage = vec![Rect { x: 0, y: 0, w: W, h: H }];
    assert!(s.commit(ID, serial, damage, true).is_none(), "the harness: commit {serial} goes to be encoded");
    let done = loop {
        let event = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("the commit encoded within 5 s").expect("the events live");
        if let Event::Encoded(done) = event {
            break done;
        }
    };
    let updates = match &done.updates {
        Ok((updates, _)) => updates.clone(),
        Err(err) => panic!("the harness: commit {serial} encodes: {err}"),
    };
    // Back home, or the next commit finds them away and is not encoded.
    let _ = s.encoded(done, None);
    updates
}

/// Acceptance T50 (1): every part of a commit carries its time, the same
/// for all of them; a commit 25 ms later carries a time 25 ms later.
#[tokio::test]
async fn stamps_at_us() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut s = Surfaces::new(tx);
    let mut window = Mirror::create(W, H).unwrap();
    window.pixels_mut().iter_mut().enumerate().for_each(|(i, b)| *b = (i * 7) as u8);
    let fd = window.fd().try_clone_to_owned().unwrap();
    s.heard_feed(ToDaemon::Surface { id: ID, width: W, height: H, scale: 1.0, opaque: true }, Some(fd), None);

    let first = encoded(&mut s, &mut rx, 1).await;
    assert!(!first.is_empty(), "the harness: commit 1 has updates");
    let at = first[0].at_us;
    assert!(at > 0, "the producer's time in commit 1: at_us {at}, 0 is «an older server»");
    assert!(first.iter().all(|u| u.at_us == at), "every part of commit 1 has its one time: {:?}", first.iter().map(|u| u.at_us).collect::<Vec<_>>());

    tokio::time::sleep(Duration::from_millis(25)).await;
    window.pixels_mut().fill(0x55);
    let second = encoded(&mut s, &mut rx, 2).await;
    let later = second[0].at_us;
    assert!(second.iter().all(|u| u.at_us == later), "every part of commit 2 has its one time");
    let gap = later.saturating_sub(at);
    assert!((20_000..=2_000_000).contains(&gap), "commit 2 came 25 ms after commit 1: at_us {later} − {at} = {gap} µs, want about 25 000");
}
