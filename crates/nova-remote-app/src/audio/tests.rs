// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Acceptance of T4 and T10 for the client's sound buffer and the file sink.
//!
//! The API these tests hold the code to:
//! - `jitter::target(rate)`, `jitter::max(rate)`, `jitter::cap(rate)` —
//!   40 ms, 80 ms and 500 ms in samples (i16, interleaved stereo) at `rate`
//!   samples a second per channel (T10: the device's rate, not only 48 kHz);
//! - `Jitter::new(rate) -> (Feed, Play)` — the two halves of one ring sized
//!   for `rate`; `Feed::push(&[u8])` takes s16 little-endian bytes of a
//!   chunk; `Play::pull(&mut [i16])` and `Play::pull_f32(&mut [f32])` fill
//!   the device's buffer; both halves give `stats()` with `underruns()` and
//!   `dropped()` (atomic, read from the network side);
//! - T11: the thrown-away samples are counted apart by why they went —
//!   `Stats::rejected()`: chunks that did not fit in a full ring (`push`; the
//!   device is not taking the sound), `Stats::trimmed()`: the oldest above
//!   80 ms (`pull`; the network brought a burst). `dropped()` stays, as
//!   their sum;
//! - `Hear::take(&mut self, seq, pcm)`, `FileHear::create(path)` with
//!   `bytes()`, `chunks()`, `gaps()`.
//!
//! Every rule of the buffer is checked at both rates a Mac's device gives
//! by default: 48 000 and 44 100. No clock anywhere: the buffer is driven by
//! calls, not by time.

use super::jitter::{self, Jitter};
use super::{FileHear, Hear};

/// The rates every buffer test runs at.
const RATES: [u32; 2] = [48_000, 44_100];

/// Samples as the wire carries them: s16 little-endian, interleaved.
fn bytes(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

/// A recognisable sample for position `i`, never 0 (silence must be told
/// apart from sound) and never -1 (the value of rejected chunks below).
fn at(i: usize) -> i16 {
    (i % 30_000) as i16 + 1
}

/// Samples `from..to` of the pattern.
fn run(from: usize, to: usize) -> Vec<i16> {
    (from..to).map(at).collect()
}

/// One 20 ms chunk at `rate`, stereo, in samples.
fn chunk(rate: u32) -> usize {
    rate as usize / 50 * 2
}

/// The sizes at `rate`: (40 ms, 80 ms, 500 ms).
fn sizes(rate: u32) -> (usize, usize, usize) {
    (jitter::target(rate), jitter::max(rate), jitter::cap(rate))
}

#[test]
fn sizes_at_48_khz_are_those_of_the_architecture() {
    // 500 ms of ring, 40 ms to start, 80 ms before old sound goes
    // (48 kHz stereo: 96 samples a millisecond).
    assert_eq!(sizes(48_000), (3_840, 7_680, 48_000));
}

#[test]
fn sizes_at_44_1_khz_are_the_same_milliseconds() {
    // 44.1 kHz stereo: 88.2 samples a millisecond.
    assert_eq!(sizes(44_100), (3_528, 7_056, 44_100));
}

#[test]
fn silence_until_40_ms_are_gathered() {
    for rate in RATES {
        let (target, _, _) = sizes(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        let mut out = [7i16; 960];
        play.pull(&mut out);
        assert!(out.iter().all(|&s| s == 0), "{rate}: an empty buffer plays silence");

        feed.push(&bytes(&run(0, target - 1)));
        out.fill(7);
        play.pull(&mut out);
        assert!(out.iter().all(|&s| s == 0), "{rate}: one sample short of 40 ms still plays silence");
        assert_eq!(play.stats().underruns(), 0, "{rate}: waiting for the first 40 ms is not an underrun");
        assert_eq!(play.stats().dropped(), 0);

        // The silence took nothing: with the last sample the buffer starts
        // at the very first one.
        feed.push(&bytes(&run(target - 1, target)));
        play.pull(&mut out);
        assert_eq!(out.to_vec(), run(0, 960), "{rate}");
    }
}

#[test]
fn at_44_1_khz_it_starts_at_its_own_40_ms_not_at_48_khz_ones() {
    // 3528 samples are 40 ms at 44.1 kHz but 36.75 ms at 48 kHz: a buffer
    // still sized for 48 kHz would keep playing silence here.
    let (mut feed, mut play) = Jitter::new(44_100);
    feed.push(&bytes(&run(0, 3_528)));
    let mut out = [0i16; 960];
    play.pull(&mut out);
    assert_eq!(out.to_vec(), run(0, 960));
}

#[test]
fn once_gathered_samples_come_in_order() {
    for rate in RATES {
        let c = chunk(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        // Chunks as the server sends them, 20 ms each; two are 40 ms.
        for i in 0..2 {
            feed.push(&bytes(&run(i * c, (i + 1) * c)));
        }
        let mut got = Vec::new();
        let mut out = vec![0i16; c];
        play.pull(&mut out);
        got.extend_from_slice(&out);
        feed.push(&bytes(&run(2 * c, 3 * c)));
        for _ in 0..2 {
            play.pull(&mut out);
            got.extend_from_slice(&out);
        }
        assert_eq!(got, run(0, 3 * c), "{rate}");
        assert_eq!(play.stats().underruns(), 0, "{rate}");
        assert_eq!(play.stats().dropped(), 0, "{rate}");
    }
}

#[test]
fn running_dry_pads_with_silence_counts_and_gathers_again() {
    for rate in RATES {
        let (target, _, _) = sizes(rate);
        let c = chunk(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        feed.push(&bytes(&run(0, target)));
        let mut first = vec![0i16; target - 500];
        play.pull(&mut first);
        assert_eq!(first, run(0, target - 500), "{rate}");

        // 500 samples are left, the device wants 1000: the tail is silence.
        let mut out = vec![7i16; 1000];
        play.pull(&mut out);
        assert_eq!(out[..500].to_vec(), run(target - 500, target), "{rate}");
        assert!(out[500..].iter().all(|&s| s == 0), "{rate}: the missing tail is silence");
        assert_eq!(play.stats().underruns(), 1, "{rate}");

        // Less than 40 ms again: silence, not a stutter of chunk-gap-chunk.
        feed.push(&bytes(&run(10_000, 10_000 + c)));
        out.fill(7);
        play.pull(&mut out);
        assert!(out.iter().all(|&s| s == 0), "{rate}: after running dry it waits for 40 ms again");
        assert_eq!(play.stats().underruns(), 1, "{rate}: waiting to gather again is not a second underrun");

        feed.push(&bytes(&run(10_000 + c, 10_000 + 2 * c)));
        play.pull(&mut out);
        assert_eq!(out, run(10_000, 11_000), "{rate}: gathered again, it plays from the first new sample");
    }
}

#[test]
fn an_exactly_drained_buffer_underruns_on_the_next_pull() {
    for rate in RATES {
        let (target, _, _) = sizes(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        feed.push(&bytes(&run(0, target)));
        let mut out = vec![0i16; target];
        play.pull(&mut out);
        assert_eq!(out, run(0, target), "{rate}");
        assert_eq!(play.stats().underruns(), 0, "{rate}: everything asked for was there");

        let mut next = [7i16; 960];
        play.pull(&mut next);
        assert!(next.iter().all(|&s| s == 0), "{rate}");
        assert_eq!(play.stats().underruns(), 1, "{rate}");
    }
}

#[test]
fn above_80_ms_the_oldest_goes_down_to_40_ms() {
    for rate in RATES {
        let (target, max, cap) = sizes(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        let n = 10_000; // a burst after the network stalled: above 80 ms
        assert!(max < n && n < cap);
        feed.push(&bytes(&run(0, n)));
        let mut got = vec![0i16; target];
        play.pull(&mut got);
        // What is left is the newest 40 ms, in order.
        assert_eq!(got, run(n - target, n), "{rate}");
        assert_eq!(play.stats().dropped(), (n - target) as u64, "{rate}");
        assert_eq!(play.stats().underruns(), 0, "{rate}");
        assert_eq!(feed.stats().dropped(), play.stats().dropped(), "{rate}: both halves see the same counters");

        // Nothing older is hiding behind: the next pull runs dry.
        let mut next = [7i16; 100];
        play.pull(&mut next);
        assert!(next.iter().all(|&s| s == 0), "{rate}");
    }
}

#[test]
fn one_sample_above_80_ms_goes_down_to_40_ms() {
    for rate in RATES {
        let (target, max, _) = sizes(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        feed.push(&bytes(&run(0, max + 1)));
        let mut got = vec![0i16; target];
        play.pull(&mut got);
        assert_eq!(got, run(max + 1 - target, max + 1), "{rate}");
        assert_eq!(play.stats().dropped(), (max + 1 - target) as u64, "{rate}");
    }
}

#[test]
fn exactly_80_ms_is_kept() {
    for rate in RATES {
        let (_, max, _) = sizes(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        feed.push(&bytes(&run(0, max)));
        let mut got = vec![0i16; max];
        play.pull(&mut got);
        assert_eq!(got, run(0, max), "{rate}: 80 ms is not above 80 ms: nothing goes");
        assert_eq!(play.stats().dropped(), 0, "{rate}");
    }
}

#[test]
fn a_full_ring_rejects_the_new_chunk_and_keeps_what_it_holds() {
    for rate in RATES {
        let (target, _, cap) = sizes(rate);
        let c = chunk(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        // The device stopped: chunks pile up to the brim (25 chunks of 20 ms
        // are 500 ms at either rate).
        assert_eq!(cap % c, 0);
        for i in 0..cap / c {
            feed.push(&bytes(&run(i * c, (i + 1) * c)));
        }
        // One more does not fit: it returns at once and is thrown away.
        feed.push(&bytes(&vec![-1i16; c]));

        // The device is back: down to the newest 40 ms of what was there.
        let mut got = vec![0i16; target];
        play.pull(&mut got);
        assert_eq!(got, run(cap - target, cap), "{rate}: the rejected chunk spoiled nothing");
        assert!(play.stats().dropped() >= (cap - target) as u64, "{rate}");

        let mut next = [7i16; 100];
        play.pull(&mut next);
        assert!(next.iter().all(|&s| s == 0), "{rate}: the rejected chunk is not played later");
    }
}

#[test]
fn the_ring_holds_500_ms_and_not_more() {
    for rate in RATES {
        let (_, _, cap) = sizes(rate);
        let (mut feed, play) = Jitter::new(rate);
        feed.push(&bytes(&run(0, cap)));
        assert_eq!(feed.stats().dropped(), 0, "{rate}: 500 ms fit");
        feed.push(&bytes(&[1i16; 2]));
        assert_eq!(play.stats().dropped(), 2, "{rate}: a sample more does not");
    }
}

#[test]
fn the_ring_takes_chunks_again_after_it_was_full() {
    for rate in RATES {
        let (target, _, cap) = sizes(rate);
        let c = chunk(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        for i in 0..cap / c {
            feed.push(&bytes(&run(i * c, (i + 1) * c)));
        }
        let mut drain = vec![0i16; target];
        play.pull(&mut drain); // drops to 40 ms and plays it
        let mut out = [0i16; 10];
        play.pull(&mut out); // runs dry

        feed.push(&bytes(&run(20_000, 20_000 + target)));
        let mut got = vec![0i16; target];
        play.pull(&mut got);
        assert_eq!(got, run(20_000, 20_000 + target), "{rate}");
    }
}

#[test]
fn pull_f32_divides_by_32768() {
    for rate in RATES {
        let (target, _, _) = sizes(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        let mut samples = vec![-32_768i16, 16_384, 0, 32_767];
        samples.resize(target, 1);
        feed.push(&bytes(&samples));
        let mut out = [9.0f32; 4];
        play.pull_f32(&mut out);
        assert_eq!(out, [-1.0, 0.5, 0.0, 32_767.0 / 32_768.0], "{rate}");
    }
}

#[test]
fn pull_f32_plays_silence_while_gathering() {
    for rate in RATES {
        let (mut feed, mut play) = Jitter::new(rate);
        feed.push(&bytes(&run(0, 100)));
        let mut out = [9.0f32; 64];
        play.pull_f32(&mut out);
        assert!(out.iter().all(|&s| s == 0.0), "{rate}");
    }
}

#[test]
fn the_halves_go_to_other_threads() {
    fn send<T: Send>(_: &T) {}
    let (feed, play) = Jitter::new(44_100);
    send(&feed);
    send(&play);
}

/// A file of its own under the temp directory, removed when dropped.
struct Temp(std::path::PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let path = std::env::temp_dir().join(format!("nova-remote-app-{}-{name}.raw", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Temp(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn file_hear_appends_chunks_and_counts_gaps() {
    let file = Temp::new("gap");
    let a = vec![1u8; 3840];
    let b: Vec<u8> = (0..3840u32).map(|i| (i % 251) as u8).collect();
    let mut hear = FileHear::create(&file.0).expect("the file opens");
    hear.take(0, &a);
    hear.take(2, &b);
    assert_eq!(hear.bytes(), 7680);
    assert_eq!(hear.chunks(), 2);
    assert_eq!(hear.gaps(), 1, "seq 1 never came");
    drop(hear);

    let on_disk = std::fs::read(&file.0).expect("the file is there");
    assert_eq!(on_disk, [a, b].concat(), "both chunks, one after the other, as they came");
}

#[test]
fn file_hear_counts_no_gap_for_seq_in_a_row() {
    let file = Temp::new("row");
    let mut hear = FileHear::create(&file.0).expect("the file opens");
    for seq in 0..3 {
        hear.take(seq, &[seq as u8; 3840]);
    }
    assert_eq!((hear.bytes(), hear.chunks(), hear.gaps()), (3 * 3840, 3, 0));
}

#[test]
fn file_hear_counts_one_gap_for_a_long_jump() {
    let file = Temp::new("jump");
    let mut hear = FileHear::create(&file.0).expect("the file opens");
    hear.take(0, &[0; 4]);
    hear.take(5, &[0; 4]);
    hear.take(6, &[0; 4]);
    hear.take(9, &[0; 4]);
    assert_eq!(hear.gaps(), 2, "a gap is a break in seq, not the number of chunks missing");
}

#[test]
fn file_hear_starts_a_fresh_file() {
    let file = Temp::new("fresh");
    std::fs::write(&file.0, b"left from an earlier run").expect("write");
    let mut hear = FileHear::create(&file.0).expect("the file opens");
    hear.take(0, &[5; 8]);
    drop(hear);
    assert_eq!(std::fs::read(&file.0).expect("read"), vec![5u8; 8]);
}

#[test]
fn file_hear_fails_for_a_place_it_cannot_write() {
    let file = Temp::new("dir");
    let path = file.0.join("no").join("such").join("dir.raw");
    assert!(FileHear::create(&path).is_err(), "a missing directory is an error, not a panic");
}

#[test]
fn file_hear_is_a_hear_for_the_network_thread() {
    let file = Temp::new("dyn");
    let mut hear: Box<dyn Hear + Send> = Box::new(FileHear::create(&file.0).expect("the file opens"));
    hear.take(0, &[1, 2, 3, 4]);
    drop(hear);
    assert_eq!(std::fs::read(&file.0).expect("read"), vec![1, 2, 3, 4]);
}

// T11 (2): why the samples went, counted apart. A device that stopped taking
// sound fills the ring and `push` throws away what comes; a network that
// brought a burst leaves more than 80 ms and `pull` throws away the oldest.
// The log tells the first as "the device is not taking the sound" and only
// the second as "the network is not keeping up", so the two must not share
// one counter.

/// The ring filled to the brim with 20 ms chunks, as when the device stopped.
fn fill(feed: &mut jitter::Feed, rate: u32) {
    let (_, _, cap) = sizes(rate);
    let c = chunk(rate);
    for i in 0..cap / c {
        feed.push(&bytes(&run(i * c, (i + 1) * c)));
    }
}

#[test]
fn a_chunk_that_does_not_fit_counts_as_rejected_not_trimmed() {
    for rate in RATES {
        let c = chunk(rate);
        let (mut feed, play) = Jitter::new(rate);
        fill(&mut feed, rate);
        assert_eq!(feed.stats().rejected(), 0, "{rate}: 500 ms fit, nothing rejected yet");
        feed.push(&bytes(&vec![-1i16; c]));
        assert_eq!(feed.stats().rejected(), c as u64, "{rate}: the whole chunk that did not fit");
        assert_eq!(feed.stats().trimmed(), 0, "{rate}: nothing was read, so nothing old was trimmed");
        assert_eq!(play.stats().rejected(), c as u64, "{rate}: both halves see the same counters");
    }
}

#[test]
fn a_device_that_is_gone_grows_only_rejected() {
    // The device's callback never runs again (AirPods switched off): every
    // chunk from then on is rejected, and none of it reads as the network.
    for rate in RATES {
        let c = chunk(rate);
        let (mut feed, play) = Jitter::new(rate);
        fill(&mut feed, rate);
        for _ in 0..250 {
            // 5 s of chunks at 20 ms
            feed.push(&bytes(&vec![-1i16; c]));
        }
        assert_eq!(play.stats().rejected(), 250 * c as u64, "{rate}");
        assert_eq!(play.stats().trimmed(), 0, "{rate}: no burst from the network");
        assert_eq!(play.stats().underruns(), 0, "{rate}: the device asked for nothing");
    }
}

#[test]
fn sound_above_80_ms_counts_as_trimmed_not_rejected() {
    for rate in RATES {
        let (target, max, cap) = sizes(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        let n = 10_000;
        assert!(max < n && n < cap);
        feed.push(&bytes(&run(0, n)));
        let mut got = vec![0i16; target];
        play.pull(&mut got);
        assert_eq!(play.stats().trimmed(), (n - target) as u64, "{rate}: the oldest down to 40 ms");
        assert_eq!(play.stats().rejected(), 0, "{rate}: everything fit in the ring");
        assert_eq!(feed.stats().trimmed(), play.stats().trimmed(), "{rate}: both halves see the same counters");
    }
}

#[test]
fn exactly_80_ms_trims_and_rejects_nothing() {
    for rate in RATES {
        let (_, max, _) = sizes(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        feed.push(&bytes(&run(0, max)));
        let mut got = vec![0i16; max];
        play.pull(&mut got);
        assert_eq!((play.stats().trimmed(), play.stats().rejected()), (0, 0), "{rate}");
    }
}

#[test]
fn a_full_ring_read_again_counts_each_cause_once() {
    // The device stalls, chunks are rejected; it comes back and reads: what
    // was above 80 ms is trimmed. Each sample is counted under one cause only.
    for rate in RATES {
        let (target, _, cap) = sizes(rate);
        let c = chunk(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        fill(&mut feed, rate);
        feed.push(&bytes(&vec![-1i16; c]));
        feed.push(&bytes(&vec![-1i16; c]));
        let mut got = vec![0i16; target];
        play.pull(&mut got);
        assert_eq!(play.stats().rejected(), 2 * c as u64, "{rate}");
        assert_eq!(play.stats().trimmed(), (cap - target) as u64, "{rate}");
    }
}

#[test]
fn dropped_is_the_sum_of_rejected_and_trimmed() {
    for rate in RATES {
        let (target, _, _) = sizes(rate);
        let c = chunk(rate);
        let (mut feed, mut play) = Jitter::new(rate);
        assert_eq!((play.stats().rejected(), play.stats().trimmed(), play.stats().dropped()), (0, 0, 0), "{rate}");
        fill(&mut feed, rate);
        feed.push(&bytes(&vec![-1i16; c]));
        let mut got = vec![0i16; target];
        play.pull(&mut got);
        let s = play.stats();
        assert!(s.rejected() > 0 && s.trimmed() > 0, "{rate}: both causes happened");
        assert_eq!(s.dropped(), s.rejected() + s.trimmed(), "{rate}");
    }
}
