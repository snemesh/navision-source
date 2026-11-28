// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A timed capture counting down: a line around what it will take, and in
//! the middle of the output the seconds left inside a ring that shrinks
//! with them, with the way out under it. It changes once a second, as the
//! number does.

use crate::chrome::Ctx;
use crate::Measure;
use nova_anim::RectF;
use nova_paint::Icon;
use nova_theme::Color;
use std::time::Duration;

/// The countdown as one output shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct CountdownView {
    /// Whole seconds left: 5, 4, … 1.
    pub seconds: u32,
    /// Of the whole delay, the part left (1 at the start).
    pub left: f32,
    /// What will be taken and the radius of its corners, in the output's
    /// coordinates; `None` for the whole output.
    pub target: Option<(RectF, f32)>,
}

/// Whole seconds left of a delay of `total` once `elapsed` went by,
/// rounded up: 5, 4, … 1, and 0 when it is over. The countdown runs on the
/// caller's clock as it is, not slowed down.
pub fn seconds_left(total: Duration, elapsed: Duration) -> u32 {
    let left = total.saturating_sub(elapsed);
    left.as_secs() as u32 + u32::from(left.subsec_nanos() > 0)
}

/// The countdown `elapsed` into a delay of `total`, over `target` (the
/// caller's: what will be taken). The part left goes in whole seconds, as
/// the number does: one picture a second.
pub fn countdown_at(total: Duration, elapsed: Duration, target: Option<(RectF, f32)>) -> CountdownView {
    let seconds = seconds_left(total, elapsed);
    CountdownView { seconds, left: seconds as f32 / total.as_secs().max(1) as f32, target }
}

/// The delay is over: the capture (or the recording) starts.
pub fn countdown_due(total: Duration, elapsed: Duration) -> bool {
    elapsed >= total
}

const DISC: f32 = 112.0;

/// The degrees of the ring for `left` of the delay, in whole steps so a
/// second's frames share one picture.
pub(super) fn sweep(left: f32) -> u16 {
    (left.clamp(0.0, 1.0) * 360.0).round() as u16
}

pub(super) fn countdown(c: &mut Ctx, v: &CountdownView, m: &mut dyn Measure) {
    if let Some((r, radius)) = v.target {
        let line = [(0.0, 0.0, 2.0, Color::rgba(1.0, 1.0, 1.0, 0.9)), (0.0, 10.0, 0.0, Color::rgba(0.0, 0.0, 0.0, 0.25))];
        c.shadows("shot-cd-target", r, radius, &line);
    }
    let z = c.input.zone;
    let r = RectF::new((z.x + z.w / 2.0 - DISC / 2.0).round(), (z.y + z.h / 2.0 - DISC / 2.0).round(), DISC, DISC);
    c.glass_pane("shot-countdown", r, DISC / 2.0, &c.glass_drops());
    let ring = RectF::new(r.x + 8.0, r.y + 8.0, DISC - 16.0, DISC - 16.0);
    c.icon(ring, Icon::Ring, c.pal().track);
    c.icon(ring, Icon::Sweep(sweep(v.left)), c.accent()[1]);
    let st = c.ts(40.0, 600, c.text_color());
    let text = v.seconds.to_string();
    let w = m.text_width(&text, &st);
    c.text((r.x + (r.w - w) / 2.0, r.y + (DISC - 40.0 * 1.3) / 2.0), text, st);
    // The way out, in a chip under the disc.
    let small = c.ts(12.0, 500, c.text2());
    let esc = "Esc — отмена";
    let ew = m.text_width(esc, &small) + 20.0;
    let chip = RectF::new((r.x + (r.w - ew) / 2.0).round(), r.y + DISC + 10.0, ew, 26.0);
    c.glass_pane("shot-countdown-esc", chip, 13.0, &c.glass_drops());
    c.text((chip.x + 10.0, chip.y + (26.0 - 12.0 * 1.3) / 2.0), esc, small);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;
    use super::*;
    use nova_paint::Prim;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// The countdown as the compositor counted it before the automaton
    /// moved here (nova-comp screen/shot/view.rs), spelt out.
    fn old_countdown(total: Duration, elapsed: Duration, target: Option<(RectF, f32)>) -> CountdownView {
        let left = total.saturating_sub(elapsed);
        let seconds = left.as_secs() as u32 + u32::from(left.subsec_nanos() > 0);
        CountdownView { seconds, left: seconds as f32 / total.as_secs().max(1) as f32, target }
    }

    #[test]
    fn shot_the_seconds_left_are_rounded_up() {
        let total = ms(3000);
        let cases = [(0, 3), (1, 3), (999, 3), (1000, 2), (1500, 2), (2000, 1), (2999, 1), (3000, 0), (4000, 0)];
        for (elapsed, seconds) in cases {
            assert_eq!(seconds_left(total, ms(elapsed)), seconds, "{elapsed} ms in");
        }
    }

    #[test]
    fn shot_the_countdown_shows_as_before_from_start_to_end() {
        let target = Some((RectF::new(100.0, 100.0, 400.0, 300.0), 12.0));
        for total in [ms(3000), ms(5000), ms(10_000)] {
            for elapsed in [0, 1, 500, 1500, 2000, 2999, 3000, 4999, 6000] {
                assert_eq!(countdown_at(total, ms(elapsed), target), old_countdown(total, ms(elapsed), target), "{total:?}, {elapsed} ms in");
            }
        }
        // The middle of a 3 s delay: two seconds on screen, two thirds of the ring.
        let mid = countdown_at(ms(3000), ms(1500), None);
        assert_eq!((mid.seconds, mid.left, sweep(mid.left)), (2, 2.0 / 3.0, 240));
        let start = countdown_at(ms(3000), Duration::ZERO, None);
        assert_eq!((start.seconds, start.left, sweep(start.left)), (3, 1.0, 360));
        assert_eq!(countdown_at(ms(3000), ms(2000), target).target, target, "the target is the caller's");
    }

    #[test]
    fn shot_a_delay_of_nothing_is_due_at_once_and_divides_by_nothing() {
        let v = countdown_at(Duration::ZERO, Duration::ZERO, None);
        assert_eq!((v.seconds, v.left), (0, 0.0));
        assert!(countdown_due(Duration::ZERO, Duration::ZERO));
    }

    #[test]
    fn shot_the_capture_is_due_when_the_delay_is_over() {
        assert!(!countdown_due(ms(3000), Duration::ZERO));
        assert!(!countdown_due(ms(3000), ms(2999)));
        assert!(countdown_due(ms(3000), ms(3000)) && countdown_due(ms(3000), ms(3500)));
    }

    #[test]
    fn the_ring_shrinks_with_the_time_left_and_the_target_is_outlined() {
        assert_eq!((sweep(1.0), sweep(0.4), sweep(0.0), sweep(3.0)), (360, 144, 0, 360));
        let theme = theme();
        let input = input(&theme);
        let cd = CountdownView { seconds: 3, left: 0.6, target: Some((RectF::new(100.0, 100.0, 400.0, 300.0), 0.0)) };
        let scene = build_shot(&input, &ShotView { countdown: Some(cd), ..Default::default() }, &mut Mono);
        assert!(scene.below.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Sweep(216), .. })));
        assert!(scene.below.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("shot-cd-target"))));
        let t = texts(&scene);
        assert!(t.iter().any(|t| t == "3") && t.iter().any(|t| t == "Esc — отмена"));
    }
}
