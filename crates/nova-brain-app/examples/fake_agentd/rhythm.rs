// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--rhythm FILE`: a real model's recorded delta timing for the rich answer.
use std::time::Duration;

/// A recorded stream (`[[ms, chars, bytes], …]`, rows not of three numbers
/// skipped): each piece's byte size and its gap after the previous one.
pub(crate) fn read(path: &str) -> Vec<(Duration, usize)> {
    let text = std::fs::read_to_string(path).expect("--rhythm FILE: readable");
    let rows: Vec<serde_json::Value> = serde_json::from_str(&text).expect("--rhythm FILE: a JSON list");
    let mut last: Option<f64> = None;
    rows.iter().filter_map(|r| Some((r.get(0)?.as_f64()?, r.get(2)?.as_u64()? as usize))).map(|(ms, bytes)| {
        let gap = last.map_or(0.0, |l| (ms - l).max(0.0));
        last = Some(ms);
        (Duration::from_secs_f64(gap / 1000.0), bytes)
    }).collect()
}
