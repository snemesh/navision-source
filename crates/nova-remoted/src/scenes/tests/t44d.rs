// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T44d:
//! the pace of the scene windows. `Scenes` keeps a pace of its own with
//! scene lanes only, so the scenes take its whole budget, not the quarter
//! kept for them against pixels; and the bytes it counts are those that
//! go on the wire, after zstd (the client takes the frames' bodies
//! packed, `takes.packed`), not the frame's CBOR before it.
//!
//! What is checked is the `Allow` of the window's next commit while its
//! first frame is in flight: it comes when the bytes in flight leave room.

use super::*;
use crate::pace::FLOOR;

/// The least RTT of 30 ms at 60 Hz: 4 frames may be in flight, so only
/// bytes hold the window's second one.
fn on_a_path(scenes: &mut Scenes) {
    scenes.path(Path { rtt: ms(30), min_rtt: ms(30), cwnd: 1 << 20 });
}

/// `n` texts of 1000 letters and digits each, of a fixed sequence that
/// zstd cannot find again (each letter about 6 bits).
fn noise(n: usize, seed: u64) -> Vec<Piece> {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            let s: String = (0..1000)
                .map(|_| {
                    // xorshift64
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    LETTERS[(x % LETTERS.len() as u64) as usize] as char
                })
                .collect();
            text(&s)
        })
        .collect()
}

/// `n` rows of one text of about 1 KiB: a page whose rows say much the
/// same, as zstd packs it to a fraction.
fn rows(n: usize) -> Vec<Piece> {
    let row = "Brain: заметка о встрече, строка журнала. ".repeat(20);
    (0..n).map(|_| text(&row)).collect()
}

/// The bytes of `list` as the client's whole frame carries them, before
/// zstd and after it (alone, at the daemon's level, without the stream's
/// history: the stream packs it no larger).
fn sizes(list: &[Piece]) -> (usize, usize) {
    let known: Vec<Lenient<Piece>> = list.iter().cloned().map(Lenient::Known).collect();
    let cbor = wire::encode(&known).unwrap();
    let packed = zstd::bulk::compress(&cbor, crate::pack::LEVEL).unwrap();
    (cbor.len(), packed.len())
}

/// The window's first frame, `list`, committed as 1001: what the daemon does.
fn first_frame(scenes: &mut Scenes, blobs: &mut Blobs, list: Vec<Piece>, now: Instant) -> Vec<Do> {
    let mut app = welcomed(scenes, blobs, W, now);
    let (seq, bytes) = app.frame(list, None);
    let mut dos = scenes.heard(W, &bytes, None, blobs, now);
    dos.extend(scenes.commit(W, 1001, seq, now));
    assert!(sent(&dos).iter().any(|(f, _)| f.serial == 1001 && f.done), "the first frame goes with its commit: {}", brief(&dos));
    dos
}

/// A page of 330 KiB whose rows repeat goes in some KiB after zstd: the
/// window's next commit is allowed at once. Counted before zstd, its
/// bytes overfill even the whole budget, and the window goes one frame a
/// round trip.
#[test]
fn scene_pace_counts_the_bytes_after_zstd() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    on_a_path(&mut scenes);
    let list = rows(320);
    let (cbor, packed) = sizes(&list);
    assert!(cbor as u64 > FLOOR && (packed as u64) < FLOOR / 8, "the case: {cbor} bytes before zstd over the floor, {packed} after it");
    let dos = first_frame(&mut scenes, &mut blobs, list, t);
    assert_eq!(
        allows(&dos),
        vec![(W, 1002)],
        "{} KiB in flight after zstd ({} KiB before): the next commit is allowed at once: {}",
        packed / KIB,
        cbor / KIB,
        brief(&dos)
    );
}

/// A frame of about 120 KiB on the wire (the Brain page with new rows,
/// Files on a new folder): more than the quarter of the floor (64 KiB),
/// less than the floor (256 KiB). The scene windows are alone in their
/// pace, so the next commit is allowed at once, not after `Presented`.
#[test]
fn scene_windows_alone_take_the_whole_budget() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    on_a_path(&mut scenes);
    let list = noise(160, 44);
    let (cbor, packed) = sizes(&list);
    let packed = packed as u64;
    assert!(packed > FLOOR / 4 + 16 * KIB as u64 && packed < FLOOR - 64 * KIB as u64, "the case: {packed} bytes after zstd ({cbor} before)");
    let dos = first_frame(&mut scenes, &mut blobs, list, t);
    assert_eq!(
        allows(&dos),
        vec![(W, 1002)],
        "{} KiB in flight of a pace of scenes alone, the budget {} KiB: the next commit is allowed at once: {}",
        packed / KIB as u64,
        FLOOR / KIB as u64,
        brief(&dos)
    );
}

/// Guard: bytes that zstd cannot pack still hold the pace. A frame of
/// more than the whole budget on the wire leaves no room for a second
/// one until the client shows it; then the next commit is allowed.
#[test]
fn bytes_zstd_cannot_pack_still_hold_the_pace() {
    let t = Instant::now();
    let (mut scenes, mut blobs) = scenes();
    on_a_path(&mut scenes);
    let list = noise(480, 7);
    let (cbor, packed) = sizes(&list);
    assert!(packed as u64 > FLOOR + 32 * KIB as u64, "the case: {packed} bytes after zstd ({cbor} before), over the floor");
    let dos = first_frame(&mut scenes, &mut blobs, list, t);
    assert!(allows(&dos).is_empty(), "{} KiB in flight after zstd, over the budget: the next commit waits: {}", packed / KIB, brief(&dos));
    let dos = scenes.client(&ToServer::Presented { id: W, serial: 1001 }, t + ms(40));
    assert_eq!(allows(&dos), vec![(W, 1002)], "the frame shown: the next commit is allowed: {}", brief(&dos));
}
