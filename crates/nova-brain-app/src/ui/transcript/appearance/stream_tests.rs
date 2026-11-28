// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! #1694 on a real stream: Claude Opus 5.5's recorded delta times and sizes
//! (task s491, `claude -p --include-partial-messages`, text not kept), births
//! as they were (each delta at arrival) against the paced ones. Pure model of
//! the same code: no window, GPU or clock. Prints its table with --nocapture.
use super::{curve, pace::LAG, Appearance};
use nova_settings::text_effect::{TextAppearance, TextEffect};
use std::time::{Duration, Instant};

const FRAME_MS: f64 = 1000.0 / 60.0;

fn deltas() -> Vec<(f64, usize)> {
    let rows: Vec<(f64, usize, usize)> = serde_json::from_str(include_str!("testdata/claude-deltas.json")).unwrap();
    rows.into_iter().map(|(ms, chars, _)| (ms, chars)).collect()
}

struct Run { births: Vec<(usize, f64)>, arrival: Vec<f64> }

fn run(paced: bool, duration: Duration) -> Run {
    let base = Instant::now();
    let look = TextAppearance { effect: TextEffect::Fade, duration_ms: duration.as_millis() as u32 };
    let mut a = Appearance::default();
    a.frame(Some(1), base, look, true);
    let (mut text, mut births, mut arrival) = (String::new(), Vec::new(), Vec::new());
    for (ms, n) in deltas() {
        text.push_str(&"x".repeat(n));
        arrival.extend(std::iter::repeat_n(ms, n));
        if !paced { births.push((n, ms)); continue; }
        // The window's own intake: every queued birth may be planned again.
        a.receive(1, &text, true, base + Duration::from_secs_f64(ms / 1000.0));
    }
    if paced {
        let ms = |at: Instant| (at - base).as_secs_f64() * 1000.0;
        births = a.last.as_ref().unwrap().births.iter().map(|b| (b.bytes.len(), ms(b.at))).collect();
    }
    Run { births, arrival }
}

struct Stats { front_p95: f64, front_max: f64, ink_max: f64, ink_p95: f64, legible_p50: f64, legible_max: f64, lag_max: f64, tail: f64 }

fn stats(r: &Run, alpha: fn(f32) -> f32, duration: Duration) -> Stats {
    let d = duration.as_secs_f64() * 1000.0;
    let a = |t: f64| f64::from(alpha(((t / d).clamp(0.0, 1.0)) as f32));
    let start = r.arrival[0];
    let end = r.births.iter().map(|b| b.1).fold(0.0, f64::max) + d;
    let ink = |t: f64| r.births.iter().map(|&(n, at)| n as f64 * a(t - at)).sum::<f64>();
    let mut deltas = Vec::new();
    let mut t = start;
    let mut was = 0.0;
    while t <= end + FRAME_MS {
        let now = ink(t);
        deltas.push(now - was);
        was = now;
        t += FRAME_MS;
    }
    deltas.sort_by(f64::total_cmp);
    // α ≥ 0.5 for each character: its birth plus the curve's crossing.
    let cross = (0..=1000).map(|k| k as f64 / 1000.0).find(|u| f64::from(alpha(*u as f32)) >= 0.5).unwrap() * d;
    let born: Vec<f64> = r.births.iter().flat_map(|&(n, at)| std::iter::repeat_n(at, n)).collect();
    let mut legible: Vec<f64> = born.iter().zip(&r.arrival).map(|(b, a)| b + cross - a).collect();
    legible.sort_by(f64::total_cmp);
    let lag_max = born.iter().zip(&r.arrival).map(|(b, a)| b - a).fold(0.0, f64::max);
    let last = *r.arrival.last().unwrap();
    let tail = born.iter().fold(0.0, |m: f64, b| m.max(*b)) + cross - last;
    let q = |v: &[f64], p: f64| v[((v.len() - 1) as f64 * p) as usize];
    // How far the appearing front jumps: characters set off in one frame.
    let mut front = std::collections::HashMap::<i64, f64>::new();
    for &(n, at) in &r.births { *front.entry(((at - start) / FRAME_MS).floor() as i64).or_default() += n as f64; }
    let mut front: Vec<f64> = front.into_values().collect();
    front.sort_by(f64::total_cmp);
    Stats { front_p95: q(&front, 0.95), front_max: *front.last().unwrap(),
        ink_max: *deltas.last().unwrap(), ink_p95: q(&deltas, 0.95), legible_p50: q(&legible, 0.5),
        legible_max: *legible.last().unwrap(), lag_max, tail }
}

fn fade(t: f32) -> f32 { curve::fade(t) }
fn fog(t: f32) -> f32 { curve::fog(t).0 }
/// The prototype's Fog keys before #1694, to compare against.
fn old_fog(t: f32) -> f32 {
    let keys = [(0.0f32, 0.0f32), (0.30, 0.12), (0.65, 0.66), (1.0, 1.0)];
    let pair = keys.windows(2).find(|p| t <= p[1].0).unwrap_or(&keys[2..]);
    let u = (t - pair[0].0) / (pair[1].0 - pair[0].0);
    pair[0].1 + (pair[1].1 - pair[0].1) * u * u * (3.0 - 2.0 * u)
}

#[test]
fn a_real_bursty_stream_appears_word_by_word_and_fog_is_legible_sooner() {
    eprintln!("effect | front chars/frame p95 / max | ink chars/frame p95 / max | legible p50 / max ms | lag max ms | tail ms");
    for ms in [650, 350] {
        let duration = Duration::from_millis(ms);
        let (was, now) = (run(false, duration), run(true, duration));
        for (name, before, after) in [("fade", fade as fn(f32) -> f32, fade as fn(f32) -> f32), ("fog", old_fog, fog)] {
            let (b, a) = (stats(&was, before, duration), stats(&now, after, duration));
            for (when, s) in [("before", &b), ("after", &a)] {
                eprintln!("{name} {ms} {when:6} | {:3.0} / {:3.0} | {:5.1} / {:5.1} | {:4.0} / {:4.0} | {:4.0} | {:4.0}",
                    s.front_p95, s.front_max, s.ink_p95, s.ink_max, s.legible_p50, s.legible_max, s.lag_max, s.tail);
            }
            assert!(a.front_max <= 0.25 * b.front_max, "{name} {ms}: a burst still sets off at once ({} vs {})", a.front_max, b.front_max);
            assert!(a.ink_max <= b.ink_max * 1.1, "{name} {ms}: more ink changes per frame ({} vs {})", a.ink_max, b.ink_max);
            assert!(a.lag_max <= LAG.as_secs_f64() * 1000.0 + 0.001, "{name} {ms}: lag {}", a.lag_max);
            if name == "fog" {
                assert!(a.legible_p50 < b.legible_p50, "{name} {ms}: legible later ({} vs {})", a.legible_p50, b.legible_p50);
            }
        }
    }
}
