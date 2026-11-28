// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new tab's screen opening in a circle over the tab before it, with no
//! time or GPU in it: from the top of the window's content under the new
//! tab, the circle grows until it covers all of it; inside it the new
//! screen, outside it the one before, dimming. The compositor draws it
//! with the window's content (`nova-comp/src/render/tab_reveal.rs`),
//! Remote Navision's client as a mask over the windows' textures, from
//! when the server told it ([`told`]).
//!
//! The curve and its time are those of `nova_shell_ui::TabDrop::reveal`
//! (which times NovaOS's own); nova-comp's tests hold the two together.

use nova_anim::{CubicBezier, RectF};
use std::time::Duration;

/// The new screen opening, s (motion time).
pub const SECS: f32 = 0.5;
/// How dim the screen before is as the new one covers the last of it.
pub const DIM: f32 = 0.6;
/// The circle's growth: a slow start from a point, then quick.
const OPEN: CubicBezier = CubicBezier { x1: 0.5, y1: 0.0, x2: 0.2, y2: 1.0 };

/// A circle about a point at the top of a window's content (logical
/// points of the screen).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
}

/// Which side of the circle a picture shows on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The new tab's screen.
    Inside,
    /// The screen of the tab before.
    Outside,
}

/// A picture cut by the circle: what of it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cut {
    pub circle: Circle,
    pub side: Side,
}

/// How far the new screen has opened, 0 to 1, `s` seconds of motion
/// after its tab was shown.
pub fn open(s: f32) -> f32 {
    OPEN.at(s / SECS)
}

/// The seconds of motion into a reveal the server told `ago_ms` (motion
/// time) after it started, `since` (wall time) it was told here: the wall
/// time is turned into motion time here (`NOVA_SLOW_MOTION`), as NovaOS
/// runs its circle.
pub fn told(ago_ms: u32, since: Duration) -> f32 {
    ago_ms as f32 / 1000.0 + nova_anim::clock::span(since).as_secs_f32()
}

/// The radius of a circle about (`cx`, top of `content`) that covers all
/// of it, a pixel to spare for its soft edge.
pub fn covering(cx: f32, content: RectF) -> f32 {
    let RectF { x, w, h, .. } = content;
    (cx - x).abs().max((x + w - cx).abs()).hypot(h) + 1.0
}

/// The circle of a screen opened `k` (0 to 1) over `content`, from
/// `from_x` on its top (under the new tab).
pub fn circle(content: RectF, from_x: f32, k: f32) -> Circle {
    Circle { x: from_x, y: content.y, radius: covering(from_x, content) * k.clamp(0.0, 1.0) }
}

/// How opaque the screen before still is, the new one opened `k`.
pub fn dim(k: f32) -> f32 {
    1.0 - DIM * k.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::CubicBezier;

    // T61: the circle as NovaOS draws it today, written out here as it
    // was before it moved (nova_shell_ui chrome/tab_drop.rs `REVEAL`,
    // `OPEN`; nova-comp render/tab_reveal.rs `covering`, `DIM`): the
    // compositor and the Mac draw it with this module, so this is what
    // keeps NovaOS's own circle as it was.

    /// `REVEAL` of nova_shell_ui's tab drop before T61.
    const OLD_REVEAL: f32 = 0.5;
    /// `OPEN` of nova_shell_ui's tab drop before T61.
    const OLD_OPEN: CubicBezier = CubicBezier { x1: 0.5, y1: 0.0, x2: 0.2, y2: 1.0 };

    /// nova-comp's `covering` before T61, `content` as (x, y, w, h).
    fn old_covering(cx: f32, (x, _, w, h): (f32, f32, f32, f32)) -> f32 {
        (cx - x).abs().max((x + w - cx).abs()).hypot(h) + 1.0
    }

    const CONTENT: RectF = RectF { x: 100.0, y: 50.0, w: 800.0, h: 600.0 };

    #[test]
    fn t61_tab_reveal_opens_on_the_old_curve_in_half_a_second() {
        assert_eq!(SECS, OLD_REVEAL, "the circle takes as long as it did");
        assert_eq!(open(0.0), 0.0, "from a point");
        for i in 0..=60 {
            let s = OLD_REVEAL * i as f32 / 50.0;
            let want = OLD_OPEN.at(s / OLD_REVEAL);
            assert!((open(s) - want).abs() < 1e-6, "at {s} s: {} where NovaOS had {want}", open(s));
        }
        assert_eq!(open(SECS), 1.0, "open by its end");
        assert_eq!(open(60.0), 1.0, "and stays open (with less motion the tab is shown 60 s in)");
        let early = open(0.05) - open(0.0);
        let mid = open(0.2) - open(0.15);
        assert!(early < mid, "a slow start from a point, then quick: {early} {mid}");
    }

    #[test]
    fn t61_tab_reveal_circle_covers_the_content_from_under_the_tab() {
        let content = (CONTENT.x, CONTENT.y, CONTENT.w, CONTENT.h);
        for cx in [100.0, 500.0, 700.0, 880.0] {
            assert_eq!(covering(cx, CONTENT), old_covering(cx, content), "from {cx}: the far corner, as NovaOS had it");
        }
        assert_eq!(covering(100.0, CONTENT), 800.0f32.hypot(600.0) + 1.0, "from the left end: the far right corner");
        let far = covering(500.0, CONTENT);
        assert_eq!(circle(CONTENT, 500.0, 0.0), Circle { x: 500.0, y: 50.0, radius: 0.0 }, "a point at the top of the content, under the tab");
        let half = circle(CONTENT, 500.0, 0.5);
        assert_eq!((half.x, half.y), (500.0, 50.0), "it grows about the same point");
        assert!((half.radius - far * 0.5).abs() < 1e-3, "halfway open: half the covering radius, {}", half.radius);
        assert!((circle(CONTENT, 500.0, 1.0).radius - far).abs() < 1e-3, "open: all of the content");
    }

    #[test]
    fn t61_tab_reveal_dims_the_tab_before_as_nova_os_did() {
        assert_eq!(DIM, 0.6);
        for k in [0.0, 0.25, 0.5, 1.0] {
            assert!((dim(k) - (1.0 - 0.6 * k)).abs() < 1e-6, "opened {k}: the tab before {} opaque", dim(k));
        }
    }

    #[test]
    fn t61_tab_reveal_told_ago_counts_from_its_start_once() {
        // Observations T51/T31c: a start told again with more `ago_ms` must
        // not take its time twice. `ago_ms` is how far in it was when sent;
        // the wall time since it came is added once, not subtracted again.
        assert!((told(0, Duration::from_millis(250)) - 0.25).abs() < 1e-4, "told as it began, 250 ms ago");
        assert!((told(200, Duration::from_millis(100)) - 0.3).abs() < 1e-4, "told 200 ms in, 100 ms ago");
        assert!((told(200, Duration::ZERO) - 0.2).abs() < 1e-4, "told 200 ms in, just now");
        assert!(told(500, Duration::ZERO) >= SECS && open(told(500, Duration::ZERO)) == 1.0, "told once it was over: open");
        assert!(told(u32::MAX, Duration::from_secs(5)).is_finite(), "no overflow on a long-gone start");
    }

    /// Marks the copy of this test binary that runs [`slowed_told`] slowed.
    const SLOWED: &str = "NOVA_TAB_REVEAL_TEST_SLOWED";

    /// Audit 5: with motion slowed (`NOVA_SLOW_MOTION`, read once a process,
    /// so in a copy of this binary) NovaOS runs the circle in motion time;
    /// the wall time since it was told here counts as motion time too, or
    /// the Mac's circle ends that many times sooner.
    #[test]
    fn audit5_tab_reveal_told_counts_the_time_since_in_motion_time() {
        if std::env::var_os(SLOWED).is_some() {
            return slowed_told();
        }
        let exe = std::env::current_exe().expect("the path of this test binary");
        let name = "windows::tab_reveal::tests::audit5_tab_reveal_told_counts_the_time_since_in_motion_time";
        let args = [name, "--exact", "--nocapture", "--test-threads=1"];
        let run = std::process::Command::new(exe).args(args).env(nova_anim::clock::VAR, "4").env(SLOWED, "1").output().expect("this test binary runs");
        let (stdout, stderr) = (String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        assert!(run.status.success() && stdout.contains("ok. 1 passed"), "{}=4: {}\n{stdout}\n{stderr}", nova_anim::clock::VAR, run.status);
    }

    fn slowed_told() {
        assert_eq!(nova_anim::clock::slowdown(), 4.0, "this copy runs with motion four times slower");
        assert!((told(0, Duration::from_millis(400)) - 0.1).abs() < 1e-4, "told as it began, 400 ms of wall time ago: 0.1 s of motion, {}", told(0, Duration::from_millis(400)));
        assert!((told(200, Duration::from_millis(400)) - 0.3).abs() < 1e-4, "told 200 ms of motion in, 400 ms of wall time ago: {}", told(200, Duration::from_millis(400)));
        assert!(open(told(0, Duration::from_millis(1000))) < 1.0, "a second of wall time is a quarter of one of motion: not open yet");
        assert_eq!(open(told(0, Duration::from_millis(2000))), 1.0, "two seconds of wall time: open, as NovaOS's");
    }
}
