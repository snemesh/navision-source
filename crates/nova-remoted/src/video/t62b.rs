// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T62b (3): a region's JPEG budget comes from the channel
//! and its quality follows it a step a frame (a constant 2 bytes a pixel
//! sends quality 90 over Wi-Fi, and a search for the quality would encode
//! a strip up to 7 times a frame).
//!
//! The contract `video/mod.rs` is held to:
//! - [`frame_budget`]`(path, frames)`: the bytes one frame may take, from
//!   the congestion window shared by the
//!   frames in flight; more channel never gives less, more frames in
//!   flight never more.
//! - [`next_quality`]`(last, bytes, budget)`: at most [`QUALITY_STEP`] from
//!   `last` — down when the last JPEG was over the budget, up when it was
//!   under a quarter of it — always within MIN_QUALITY..=MAX_QUALITY.

use super::*;
use crate::pace::Path;
use jpeg::{MAX_QUALITY, MIN_QUALITY};
use std::time::Duration;

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;

fn path(cwnd: u64) -> Path {
    Path { rtt: Duration::from_millis(20), min_rtt: Duration::from_millis(20), cwnd }
}

#[test]
fn frame_budget_follows_the_channel() {
    // Wi-Fi with a short congestion window: four frames share 64 KiB.
    let small = frame_budget(path(64 * KIB), 4);
    assert!(small > 0, "a channel holds some bytes a frame");
    assert!(small <= 64 * KIB, "64 KiB of congestion window, 4 frames in flight: {small} B a frame, more than the channel holds");
    let big = frame_budget(path(64 * MIB), 4);
    assert!(big >= MIB, "64 MiB of congestion window: {big} B a frame, want at least 1 MiB");
    let mut last = 0;
    for cwnd in [16 * KIB, 64 * KIB, 256 * KIB, MIB, 8 * MIB] {
        let b = frame_budget(path(cwnd), 4);
        assert!(b >= last, "cwnd {cwnd}: budget {b} under that of a smaller window ({last})");
        last = b;
    }
    let (two, eight) = (frame_budget(path(MIB), 2), frame_budget(path(MIB), 8));
    assert!(eight <= two, "8 frames in flight take less each than 2: {eight} > {two}");
    assert!(eight < two, "the frames in flight share the channel: 8 frames get {eight} B each, as 2 do ({two})");
    // No frames said, no window yet: no panic, still a budget.
    let _ = frame_budget(path(MIB), 0);
    let _ = frame_budget(Path::default(), 0);
}

#[test]
fn quality_steps_down_over_the_budget() {
    assert!(QUALITY_STEP > 0 && QUALITY_STEP <= 20, "a step of {QUALITY_STEP}: a frame moves the quality, but by a step");
    let mut q = MAX_QUALITY;
    let mut frames = 0;
    while q > MIN_QUALITY {
        let next = next_quality(q, 10 * MIB, 64 * KIB);
        assert!(next < q, "a JPEG of 10 MiB against a budget of 64 KiB: quality {next} after {q}, want lower");
        assert!(q - next <= QUALITY_STEP, "quality {q} → {next}: more than a step ({QUALITY_STEP}) in one frame");
        q = next;
        frames += 1;
        assert!(frames <= 100, "the quality never reaches the lowest");
    }
    assert!(frames > 1, "from the highest to the lowest in one frame: a search, not a step");
    assert_eq!(next_quality(MIN_QUALITY, 10 * MIB, 64 * KIB), MIN_QUALITY, "under the lowest quality it goes no further");
}

#[test]
fn quality_steps_up_well_under_the_budget() {
    let mut q = MIN_QUALITY;
    let mut frames = 0;
    while q < MAX_QUALITY {
        let next = next_quality(q, KIB, 64 * MIB);
        assert!(next > q, "a JPEG of 1 KiB against a budget of 64 MiB: quality {next} after {q}, want higher");
        assert!(next - q <= QUALITY_STEP, "quality {q} → {next}: more than a step ({QUALITY_STEP}) in one frame");
        q = next;
        frames += 1;
        assert!(frames <= 100, "the quality never reaches the highest");
    }
    assert_eq!(next_quality(MAX_QUALITY, KIB, 64 * MIB), MAX_QUALITY, "over the highest quality it goes no further");
}

/// Whatever is said, a step at most and within the range; a quality given
/// out of the range comes back into it.
#[test]
fn quality_moves_a_step_at_most() {
    for last in [0, 1, MIN_QUALITY, 47, MAX_QUALITY, 100, 255] {
        for (bytes, budget) in [(0, 0), (0, MIB), (MIB, 0), (MIB, MIB), (MIB / 2, MIB), (u64::MAX, 1), (1, u64::MAX)] {
            let q = next_quality(last, bytes, budget);
            assert!((MIN_QUALITY..=MAX_QUALITY).contains(&q), "last {last}, {bytes} B of {budget}: quality {q} out of range");
            let from = last.clamp(MIN_QUALITY, MAX_QUALITY);
            assert!(q.abs_diff(from) <= QUALITY_STEP, "last {last}, {bytes} B of {budget}: quality {q}, more than a step from {from}");
        }
    }
}
