// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Animation time: how far motion goes between two moments. Every
//! animation — the compositor's and every app's — turns the wall clock
//! into its own seconds here, so one switch slows all of them at once:
//! `NOVA_SLOW_MOTION=4` runs each spring, tween and fade four times
//! slower, as macOS's slow animations do. Headless checks that catch a
//! motion midway set it on a software renderer, where a frame takes many
//! times longer than on a monitor (`scripts/headless_desk.py`,
//! `Desk(slow=True)`). Unset, animation time is wall time: nothing changes.
//!
//! Only motion is slowed. Timers (a toast's stay, a caret's blink, a
//! service's patience) and the times clients hear stay on the wall clock.
//!
//! `NOVA_MOTION_FRAMES=60` ([`FRAMES_VAR`]) goes further, for counted
//! headless checks (`check-hitch`): motion moves by frames, not by the
//! wall clock. Each frame the process draws ([`frame_drawn`]) moves every
//! animation by one 60th of a second, however long the frame took. A
//! runner that draws slower then takes longer over the same motion, but
//! every frame of it shows the same step: what a frame shades and the
//! glass it makes no longer depend on the runner's speed (#1166, #886).

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The variable that slows every animation of a process by its value.
pub const VAR: &str = "NOVA_SLOW_MOTION";

/// The most a test may slow motion by: past it a spring of 0.3 s takes
/// longer than a check waits for the screen to settle.
const MOST: f32 = 20.0;

static SLOWDOWN: OnceLock<f32> = OnceLock::new();

/// How many times slower than real every animation runs: 1 unless
/// [`VAR`] says otherwise; read once, for the life of the process.
pub fn slowdown() -> f32 {
    *SLOWDOWN.get_or_init(|| parse(std::env::var(VAR).ok().as_deref()))
}

/// [`VAR`]'s value: a number from 1 to [`MOST`]; anything else is 1.
fn parse(value: Option<&str>) -> f32 {
    value.and_then(|v| v.trim().parse::<f32>().ok()).filter(|k| k.is_finite() && *k >= 1.0).map_or(1.0, |k| k.min(MOST))
}

/// The variable that moves motion by frames drawn: frames a second.
pub const FRAMES_VAR: &str = "NOVA_MOTION_FRAMES";

/// Frames drawn kept to count motion by ([`FRAMES_VAR`]): a minute at
/// 60 Hz, longer than any one motion runs. A moment before the first
/// frame counts every frame since (the orb's and the wallpaper's motion
/// run from the start); one between it and the frames kept counts from
/// the oldest kept.
const KEPT: usize = 3600;

/// The frames drawn: the last [`KEPT`], how many went before them, and when
/// the first of all was drawn.
struct Drawn {
    kept: VecDeque<Instant>,
    gone: usize,
    first: Option<Instant>,
}

static BY_FRAMES: OnceLock<Option<f64>> = OnceLock::new();
static DRAWN: Mutex<Drawn> = Mutex::new(Drawn { kept: VecDeque::new(), gone: 0, first: None });

/// Frames a second motion moves by, when [`FRAMES_VAR`] says so; read
/// once, for the life of the process.
pub fn by_frames() -> Option<f64> {
    *BY_FRAMES.get_or_init(|| parse_rate(std::env::var(FRAMES_VAR).ok().as_deref()))
}

/// [`FRAMES_VAR`]'s value: a rate from 1 to 1000 frames a second.
fn parse_rate(value: Option<&str>) -> Option<f64> {
    value.and_then(|v| v.trim().parse::<f64>().ok()).filter(|hz| hz.is_finite() && (1.0..=1000.0).contains(hz))
}

/// A frame was drawn `at`: with [`FRAMES_VAR`] set, every motion moves one
/// step on. Nothing otherwise.
pub fn frame_drawn(at: Instant) {
    if by_frames().is_some() {
        DRAWN.lock().unwrap_or_else(|e| e.into_inner()).push(at);
    }
}

impl Drawn {
    fn push(&mut self, at: Instant) {
        if self.kept.back().is_some_and(|last| *last > at) {
            return;
        }
        self.first.get_or_insert(at);
        self.kept.push_back(at);
        if self.kept.len() > KEPT {
            self.kept.pop_front();
            self.gone += 1;
        }
    }

    /// Frames drawn up to `t` and with it.
    fn upto(&self, t: Instant) -> usize {
        if self.first.is_none_or(|first| t < first) {
            return 0;
        }
        self.gone + self.kept.partition_point(|f| *f <= t)
    }

    /// Frames drawn after `from`, up to `to` and with it.
    fn between(&self, from: Instant, to: Instant) -> usize {
        self.upto(to).saturating_sub(self.upto(from))
    }
}

/// The motion from `from` to `to`: the wall time between them, slowed by
/// [`VAR`]; with [`FRAMES_VAR`] in a process that draws frames, the frames
/// drawn between them at its rate. None when `to` is earlier.
pub fn ago(from: Instant, to: Instant) -> Duration {
    let frames = by_frames().and_then(|hz| {
        let drawn = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
        drawn.first.map(|_| drawn.between(from, to) as f64 / hz)
    });
    match frames {
        Some(secs) => span(Duration::from_secs_f64(secs)),
        // A process that draws no frames of its own (an app the compositor
        // started, which inherits the variable) moves on the wall clock.
        None => span(to.saturating_duration_since(from)),
    }
}

/// The animation time in the wall time `wall`. Only for a span with no
/// moments to count frames between (one a server told): motion between
/// two moments is [`ago`], which moves by frames too.
pub fn span(wall: Duration) -> Duration {
    scaled(wall, slowdown())
}

fn scaled(wall: Duration, slowdown: f32) -> Duration {
    if slowdown == 1.0 {
        wall
    } else {
        // f64: in f32 400 ms / 4 comes out 100.000001 ms on aarch64.
        wall.div_f64(f64::from(slowdown))
    }
}

/// The wall time an animation of `motion` takes: what a deadline for
/// its end is set by. With [`FRAMES_VAR`] it may take longer: whether it
/// is over is [`ago`]'s to say, the deadline only wakes to look.
pub fn stretch(motion: Duration) -> Duration {
    if slowdown() == 1.0 {
        motion
    } else {
        motion.mul_f64(f64::from(slowdown()))
    }
}

/// Seconds of motion from `from` to `to`; none when `to` is earlier.
pub fn between(from: Instant, to: Instant) -> f32 {
    ago(from, to).as_secs_f32()
}

/// Seconds of motion from the last step to `now`: none for the first
/// (`last` is `None`), which only sets off from where it stands.
pub fn since(last: Option<Instant>, now: Instant) -> f32 {
    last.map_or(0.0, |t| between(t, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_or_nonsense_is_real_time() {
        for v in [None, Some(""), Some("fast"), Some("0.5"), Some("-3"), Some("NaN"), Some("inf")] {
            assert_eq!(parse(v), 1.0, "{v:?}");
        }
    }

    #[test]
    fn a_slowdown_is_read_and_capped() {
        assert_eq!(parse(Some("4")), 4.0);
        assert_eq!(parse(Some(" 2.5 ")), 2.5);
        assert_eq!(parse(Some("1000")), MOST);
    }

    #[test]
    fn real_time_is_left_as_it_is() {
        let d = Duration::from_nanos(16_666_667);
        assert_eq!(scaled(d, 1.0), d, "not a nanosecond lost to floats");
    }

    #[test]
    fn slowed_motion_covers_a_share_of_the_wall_time() {
        assert_eq!(scaled(Duration::from_millis(400), 4.0), Duration::from_millis(100));
    }

    #[test]
    fn a_frame_rate_is_read_or_nothing() {
        assert_eq!(parse_rate(Some("60")), Some(60.0));
        for v in [None, Some(""), Some("0"), Some("-60"), Some("fast"), Some("1e9"), Some("NaN")] {
            assert_eq!(parse_rate(v), None, "{v:?}");
        }
    }

    #[test]
    fn motion_by_frames_counts_the_frames_between_two_moments() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // Three frames, the second 400 ms late: motion sees three steps.
        let mut drawn = Drawn { kept: VecDeque::new(), gone: 0, first: None };
        for ms in [16, 416, 432] {
            drawn.push(at(ms));
        }
        drawn.push(at(10));
        assert_eq!(drawn.between(t0, at(1000)), 3, "a frame drawn before the last is not counted");
        assert_eq!(drawn.between(at(16), at(432)), 2, "a frame at `from` is before it");
        assert_eq!(drawn.between(at(17), at(415)), 0, "however long the wait");
        assert_eq!(drawn.between(at(500), t0), 0, "a step back moves nothing");
    }

    #[test]
    fn motion_from_the_start_counts_frames_no_longer_kept() {
        let t0 = Instant::now();
        let mut drawn = Drawn { kept: VecDeque::new(), gone: 0, first: None };
        for i in 1..=(KEPT as u64 + 10) {
            drawn.push(t0 + Duration::from_millis(i));
        }
        assert_eq!(drawn.between(t0, t0 + Duration::from_secs(60)), KEPT + 10, "the orb's motion goes on past a minute");
    }

    #[test]
    fn the_first_step_and_a_step_back_move_nothing() {
        let t0 = Instant::now();
        assert_eq!(since(None, t0), 0.0);
        assert_eq!(between(t0 + Duration::from_millis(5), t0), 0.0);
        assert_eq!(since(Some(t0), t0 + Duration::from_millis(250)), span(Duration::from_millis(250)).as_secs_f32());
    }
}
