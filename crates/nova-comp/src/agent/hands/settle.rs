// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Wait until the screen settles»: a request is answered once no frame
//! has drawn anything new for its quiet time, or at its deadline. The
//! signal is the frame clock's scene changes (client commits, shell
//! changes), and a window on screen that has not answered a configure yet
//! counts as changing until it does; the pointer and the wallpaper's own
//! drift do not count. A wait for one window counts only that window's
//! frames and its answer to a configure: a clock or a load graph elsewhere
//! does not keep it waiting. A wait for a part of the desktop, or one that
//! does not count small redraws, counts a window's frame by what it redrew
//! there ([`changed_px`]): a spinner in a corner, a blinking caret or the
//! seconds of a clock do not keep it waiting. Pure: the compositor feeds it
//! the time of the last change and what each frame redrew.

use std::time::{Duration, Instant};

/// One client waiting for the screen to settle.
#[derive(Debug, Clone, PartialEq)]
pub struct Settle {
    pub client: u64,
    pub since: Instant,
    pub quiet: Duration,
    pub deadline: Instant,
    /// Only the compositor's own changes count, not clients' frames (`nova-ctl settle --own`).
    pub own: bool,
    /// Only this window counts ([`nova_ipc::Request::WaitSettled`]'s `window`).
    pub window: Option<nova_core::WindowId>,
    /// When that window last drew, since the wait began; for a wait by
    /// [`Self::filtered`] changes, when a window's frame last counted.
    pub window_drew: Option<Instant>,
    /// Only changes inside this part of the desktop count (logical pixels).
    pub area: Option<nova_core::Rect>,
    /// A window's frame redrawing less than this (logical pixels²) does not count.
    pub min_px: f32,
}

impl Settle {
    pub fn new(client: u64, now: Instant, quiet_ms: u64, timeout_ms: u64) -> Self {
        let (quiet, deadline) = (Duration::from_millis(quiet_ms), now + Duration::from_millis(timeout_ms));
        Self { client, since: now, quiet, deadline, own: false, window: None, window_drew: None, area: None, min_px: 0.0 }
    }

    /// A wait for the whole desktop that counts windows' frames by what
    /// they redrew: in an area, or at least `min_px` of it.
    pub fn filtered(&self) -> bool {
        self.window.is_none() && !self.own && (self.area.is_some() || self.min_px > 0.0)
    }

    /// Whether a frame of window `id` that redrew `damage` (desktop
    /// rectangles, logical pixels) keeps this wait going.
    pub fn counts(&self, id: nova_core::WindowId, damage: &[nova_core::Rect]) -> bool {
        match self.window {
            Some(w) => w == id,
            None if self.filtered() => {
                let px = changed_px(damage, self.area);
                px > 0.0 && px >= self.min_px
            }
            None => false,
        }
    }

    /// Window `id` drew `damage` at `now`: a wait it counts for starts its quiet again.
    pub fn drew(&mut self, id: nova_core::WindowId, damage: &[nova_core::Rect], now: Instant) {
        if self.counts(id, damage) {
            self.window_drew = Some(now);
        }
    }

    /// Settled (`Some(true)`), out of time (`Some(false)`) or still waiting,
    /// with the screen last changed at `changed` (if ever).
    pub fn verdict(&self, changed: Option<Instant>, now: Instant) -> Option<bool> {
        if now >= self.quiet_from(changed) + self.quiet {
            Some(true)
        } else if now >= self.deadline {
            Some(false)
        } else {
            None
        }
    }

    /// When to look again.
    pub fn due(&self, changed: Option<Instant>) -> Instant {
        (self.quiet_from(changed) + self.quiet).min(self.deadline)
    }

    /// Quiet is counted from the request at the earliest.
    fn quiet_from(&self, changed: Option<Instant>) -> Instant {
        changed.map_or(self.since, |c| c.max(self.since))
    }

    pub fn waited_ms(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.since).as_millis() as u64
    }
}

/// Logical pixels² of `damage` inside `area` (all of it without one);
/// overlapping rectangles are counted once each, as clients send them
/// (an estimate is enough: it is compared with a threshold).
pub fn changed_px(damage: &[nova_core::Rect], area: Option<nova_core::Rect>) -> f32 {
    damage
        .iter()
        .map(|r| match area {
            None => r.w.max(0.0) * r.h.max(0.0),
            Some(a) => {
                let w = (r.x + r.w).min(a.x + a.w) - r.x.max(a.x);
                let h = (r.y + r.h).min(a.y + a.h) - r.y.max(a.y);
                w.max(0.0) * h.max(0.0)
            }
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_after_the_last_change_or_the_deadline() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let w = Settle::new(1, t0, 400, 2000);
        // Nothing changed since before the request: quiet from the request.
        assert_eq!(w.verdict(Some(t0 - ms(5000)), t0 + ms(399)), None);
        assert_eq!(w.verdict(None, t0 + ms(400)), Some(true));
        assert_eq!(w.due(None), t0 + ms(400));
        // A change at 300 ms pushes it to 700 ms.
        assert_eq!(w.verdict(Some(t0 + ms(300)), t0 + ms(500)), None);
        assert_eq!(w.due(Some(t0 + ms(300))), t0 + ms(700));
        assert_eq!(w.verdict(Some(t0 + ms(300)), t0 + ms(700)), Some(true));
        // Changing all the time: out of time at the deadline.
        assert_eq!(w.verdict(Some(t0 + ms(1990)), t0 + ms(2000)), Some(false));
        assert_eq!(w.due(Some(t0 + ms(1990))), t0 + ms(2000));
        assert_eq!(w.waited_ms(t0 + ms(2000)), 2000);
    }

    #[test]
    fn a_wait_for_one_window_hears_only_its_frames() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let (page, clock) = (nova_core::WindowId(3), nova_core::WindowId(4));
        let mut w = Settle { window: Some(page), ..Settle::new(1, t0, 400, 2000) };
        let any = [nova_core::Rect::new(0.0, 0.0, 10.0, 10.0)];
        w.drew(clock, &any, t0 + ms(100));
        assert_eq!(w.window_drew, None, "another window's frame is not this one's");
        w.drew(page, &[], t0 + ms(300));
        assert_eq!(w.window_drew, Some(t0 + ms(300)));
        assert_eq!(w.verdict(w.window_drew, t0 + ms(700)), Some(true));
    }

    #[test]
    fn redrawn_pixels_are_counted_inside_the_area() {
        let r = nova_core::Rect::new;
        let damage = [r(0.0, 0.0, 100.0, 50.0), r(500.0, 500.0, 10.0, 10.0)];
        assert_eq!(changed_px(&damage, None), 5100.0);
        assert_eq!(changed_px(&damage, Some(r(50.0, 0.0, 1000.0, 25.0))), 1250.0, "only what is inside");
        assert_eq!(changed_px(&damage, Some(r(200.0, 200.0, 100.0, 100.0))), 0.0);
    }

    /// The agent waits for a dialog in the middle of the page while a
    /// spinner turns in a corner and the clock ticks in the top bar.
    #[test]
    fn small_or_far_redraws_do_not_keep_a_filtered_wait() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let r = nova_core::Rect::new;
        let (page, clock) = (nova_core::WindowId(3), nova_core::WindowId(4));
        let dialog = r(400.0, 300.0, 600.0, 400.0);
        let mut w = Settle { area: Some(dialog), min_px: 2500.0, ..Settle::new(1, t0, 400, 2000) };
        assert!(w.filtered());
        w.drew(clock, &[r(1800.0, 4.0, 60.0, 16.0)], t0 + ms(100));
        w.drew(page, &[r(410.0, 310.0, 24.0, 24.0)], t0 + ms(150));
        assert_eq!(w.window_drew, None, "a clock far away and a spinner inside, both small");
        w.drew(page, &[r(0.0, 0.0, 2000.0, 1000.0)], t0 + ms(300));
        assert_eq!(w.window_drew, Some(t0 + ms(300)), "the page redrawn under the dialog");
        // Without an area: every window, but only big redraws.
        let mut all = Settle { min_px: 2500.0, ..Settle::new(1, t0, 400, 2000) };
        all.drew(clock, &[r(1800.0, 4.0, 60.0, 16.0)], t0 + ms(100));
        assert_eq!(all.window_drew, None);
        all.drew(clock, &[r(0.0, 0.0, 300.0, 200.0)], t0 + ms(200));
        assert_eq!(all.window_drew, Some(t0 + ms(200)));
        // A wait for one window or the compositor's own is never filtered.
        assert!(!Settle { window: Some(page), min_px: 2500.0, ..Settle::new(1, t0, 400, 2000) }.filtered());
        assert!(!Settle { own: true, min_px: 2500.0, ..Settle::new(1, t0, 400, 2000) }.filtered());
        assert!(!Settle::new(1, t0, 400, 2000).filtered());
    }
}
