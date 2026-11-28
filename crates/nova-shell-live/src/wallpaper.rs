// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new wallpaper dissolving in over the one before it: the kit's «Смена
//! обоев». NovaOS's compositor runs it on its frame clock
//! (`nova-comp/src/chrome/wallpaper.rs`); Remote Navision's client runs the
//! same dissolve from when it was told of the change
//! (`nova-remote-client/src/local/wall.rs`).

use nova_anim::{CubicBezier, Fade, Tween};
use std::time::Duration;

/// The kit's «Смена обоев»: 450 ms, `cubic-bezier(.45, 0, .55, 1)`.
pub const CHANGE: Fade = Fade { secs: 0.45, curve: CubicBezier { x1: 0.45, y1: 0.0, x2: 0.55, y2: 1.0 } };

/// How a new wallpaper dissolves in: [`CHANGE`], or with less motion
/// (`motion` off) the short dissolve every role has.
pub fn fade(motion: bool) -> Fade {
    if motion {
        CHANGE
    } else {
        Fade::DISSOLVE
    }
}

/// The new wallpaper's opacity over the one before it `since` (wall time)
/// its change began: 0 at the start, 1 once in.
pub fn alpha(since: Duration) -> f32 {
    alpha_on(CHANGE, since)
}

/// [`alpha`] on `fade`: a tween from 0 run to 1 on it, as the compositor's.
pub fn alpha_on(fade: Fade, since: Duration) -> f32 {
    alpha_told(fade, 0, since)
}

/// [`alpha_on`] of a change the server told `ago_ms` (motion time) into
/// it, `since` (wall time) it was told.
pub fn alpha_told(fade: Fade, ago_ms: u32, since: Duration) -> f32 {
    let mut way = Tween::new(0.0);
    fade.run(&mut way, 1.0);
    let motion = Duration::from_millis(u64::from(ago_ms)) + nova_anim::clock::span(since);
    way.step(motion.as_secs_f32());
    way.value()
}

/// The wall time on this side of `ago_ms` (motion time) the server told.
pub fn told_ago(ago_ms: u32) -> Duration {
    nova_anim::clock::stretch(Duration::from_millis(u64::from(ago_ms)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::Tween;

    /// The compositor's dissolve (`nova-comp` `chrome::wallpaper::Dissolve`):
    /// a tween from 0 run to 1 on `CHANGE`, stepped once by `ms`.
    fn compositors(ms: u64) -> f32 {
        let mut way = Tween::new(0.0);
        CHANGE.run(&mut way, 1.0);
        way.step(nova_anim::clock::span(Duration::from_millis(ms)).as_secs_f32());
        way.value()
    }

    #[test]
    fn wallpaper_change_is_the_kits_450_ms_along_its_curve() {
        assert_eq!(CHANGE.secs, 0.45, "«Смена обоев» takes 450 ms");
        assert_eq!(CHANGE.curve, CubicBezier { x1: 0.45, y1: 0.0, x2: 0.55, y2: 1.0 }, "along cubic-bezier(.45, 0, .55, 1)");
    }

    #[test]
    fn wallpaper_alpha_starts_unseen_is_half_way_at_half_time_and_rests_in() {
        assert_eq!(alpha(Duration::ZERO), 0.0, "a new one starts unseen");
        let half = alpha(Duration::from_millis(225));
        assert!((half - 0.5).abs() < 1e-3, "the curve is symmetric: half way at half time ({half})");
        assert_eq!(alpha(Duration::from_millis(450)), 1.0, "in at 450 ms");
        assert_eq!(alpha(Duration::from_secs(5)), 1.0, "and stays in");
    }

    #[test]
    fn wallpaper_alpha_is_the_compositors_tween() {
        for ms in [0, 1, 50, 100, 225, 300, 400, 449, 450, 2000] {
            let (ours, theirs) = (alpha(Duration::from_millis(ms)), compositors(ms));
            assert!((ours - theirs).abs() < 1e-4, "at {ms} ms: {ours}, the compositor's {theirs}");
        }
    }

    #[test]
    fn wallpaper_alpha_grows_only() {
        let mut last = -1.0;
        for ms in (0..=460).step_by(10) {
            let a = alpha(Duration::from_millis(ms));
            assert!((0.0..=1.0).contains(&a) && a >= last, "at {ms} ms: {a} after {last}");
            last = a;
        }
    }
}
