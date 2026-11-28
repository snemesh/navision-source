// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the lock screen's field moves, as macOS's does: the caret blinks
//! while the user may type, the field shakes when the password was wrong
//! (with «Меньше движения» it dims and comes back instead), and nothing
//! moves once the screen is left alone. The timing is the shell's
//! ([`nova_shell_ui::LockLook`]), one clock with the Mac's; here
//! [`super::own`] asks it what to draw now and when the next change is due.

use crate::{frame::clock::Redraw, state::NovaState};
use nova_shell_ui::LockLook;
use std::time::Instant;

#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
const BLINK: Duration = LockLook::BLINK;
#[cfg(test)]
const BLINK_FOR: Duration = LockLook::BLINK_FOR;
#[cfg(test)]
const AWAKE_FOR: Duration = LockLook::AWAKE_FOR;
#[cfg(test)]
const SHAKE: Duration = LockLook::SHAKE;

/// The field's caret and its shake.
#[derive(Debug, Default, Clone, Copy)]
pub struct Look {
    look: LockLook,
    /// The caret and the screen's wakefulness the last frame showed.
    drawn: Option<(bool, bool)>,
}

impl Look {
    /// Something happened on the screen: the caret blinks from lit again.
    pub fn wake(&mut self, now: Instant) {
        self.look.wake(now);
    }

    /// Esc on an empty field: back to rest.
    pub fn rest(&mut self) {
        self.look.rest();
    }

    /// The user is at the screen at `now`.
    pub fn awake(&self, now: Instant) -> bool {
        self.look.awake(now)
    }

    /// When the screen rests again, if it is awake.
    pub fn next_rest(&self, now: Instant) -> Option<Instant> {
        self.look.next_rest(now)
    }

    /// The password was wrong.
    pub fn shake(&mut self, now: Instant) {
        self.look.shake(now);
    }

    /// Whether the caret is lit at `now` (always, without motion).
    pub fn caret(&self, now: Instant, motion: bool) -> bool {
        self.look.caret(now, motion)
    }

    /// The field at `now`: how far it is pushed sideways and how much of it shows.
    pub fn field(&self, now: Instant, motion: bool) -> (f32, f32) {
        self.look.field(now, motion)
    }

    /// The field moves at `now`: a frame per vblank.
    pub fn moving(&self, now: Instant) -> bool {
        self.look.moving(now)
    }

    /// When the caret turns next, if it still blinks.
    pub fn next_blink(&self, now: Instant, motion: bool) -> Option<Instant> {
        self.look.next_blink(now, motion)
    }
}

impl NovaState {
    /// When the own screen's caret started blinking and its field last
    /// shook, for a client that runs them itself.
    pub fn lock_moments(&self) -> (Option<Instant>, Option<Instant>) {
        (self.lock.look.look.woke(), self.lock.look.look.shaken())
    }

    /// The caret lit at `now` on the own screen: awake, nothing being checked.
    pub fn lock_caret(&self, now: Instant) -> bool {
        self.lock_awake(now) && !self.lock.entry().checking() && self.lock.look.caret(now, self.settings.motion())
    }

    /// The field's push sideways and opacity at `now`.
    pub fn lock_field(&self, now: Instant) -> (f32, f32) {
        self.lock.look.field(now, self.settings.motion())
    }

    /// Once per pass: a frame when the caret turned, the screen went back
    /// to rest, or the field shakes — on the own screen, while it is seen.
    pub fn lock_tick(&mut self, now: Instant) {
        if !self.own_lock_shown() || !self.session.active() {
            return;
        }
        let shown = (self.lock_caret(now), self.lock_awake(now));
        if self.lock.look.moving(now) || self.lock.look.drawn != Some(shown) {
            self.lock.look.drawn = Some(shown);
            self.frame.redraw(Redraw::Lock);
        }
    }

    /// When the own screen changes next: every vblank while the field
    /// shakes, else the caret's next turn or the return to rest; nothing
    /// once it is still.
    pub fn lock_next(&self, now: Instant) -> Option<Instant> {
        if !self.own_lock_shown() || !self.session.active() {
            return None;
        }
        let look = &self.lock.look;
        if look.moving(now) {
            return Some(self.frame.next_vblank(now));
        }
        let blink = self.lock_awake(now).then(|| look.next_blink(now, self.settings.motion())).flatten();
        [blink, look.next_rest(now)].into_iter().flatten().min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caret_blinks_after_a_key_then_stays_lit() {
        let t0 = Instant::now();
        let mut l = Look::default();
        assert!(l.caret(t0, true), "lit before anything happened");
        assert_eq!(l.next_blink(t0, true), None, "and nothing is due");
        l.wake(t0);
        assert!(l.caret(t0, true));
        assert!(!l.caret(t0 + BLINK, true), "off after half a blink");
        assert!(l.caret(t0 + BLINK * 2, true));
        assert_eq!(l.next_blink(t0 + Duration::from_millis(10), true), Some(t0 + BLINK));
        assert!(l.caret(t0 + BLINK_FOR + BLINK, true), "left alone it stays lit");
        assert_eq!(l.next_blink(t0 + BLINK_FOR, true), None, "and wakes nothing");
        assert!(l.caret(t0 + BLINK, false) && l.next_blink(t0, false).is_none(), "no blinking with «Меньше движения»");
    }

    #[test]
    fn the_screen_wakes_on_a_key_and_rests_when_left() {
        let t0 = Instant::now();
        let mut l = Look::default();
        assert!(!l.awake(t0) && l.next_rest(t0).is_none(), "at rest, nothing due");
        l.wake(t0);
        assert!(l.awake(t0 + AWAKE_FOR / 2));
        assert_eq!(l.next_rest(t0), Some(t0 + AWAKE_FOR));
        assert!(!l.awake(t0 + AWAKE_FOR), "left alone it rests");
        l.wake(t0);
        l.rest();
        assert!(!l.awake(t0), "Esc rests it at once");
    }

    #[test]
    fn a_wrong_password_shakes_the_field_or_dims_it() {
        let t0 = Instant::now();
        let mut l = Look::default();
        assert_eq!(l.field(t0, true), (0.0, 1.0));
        l.shake(t0);
        assert!(l.moving(t0 + Duration::from_millis(100)));
        let (dx, alpha) = l.field(t0 + Duration::from_millis(30), true);
        assert!(dx.abs() > 1.0 && alpha == 1.0, "it swings: {dx}");
        let (dx, alpha) = l.field(t0 + SHAKE / 2, false);
        assert!(dx == 0.0 && alpha < 0.5, "without motion it dims instead: {alpha}");
        assert_eq!(l.field(t0 + SHAKE, true), (0.0, 1.0), "and rests after");
        assert!(!l.moving(t0 + SHAKE));
    }

    // T53: the look lives in the shell (`nova_shell_ui::LockLook`), so that
    // the Mac runs the same clock; the compositor's is that one: on one
    // timeline (a key, a wrong password, a key again) the two draw the
    // same caret and the same field and wake at the same moments.
    #[test]
    fn lock_look_is_the_shells() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let (mut ours, mut shells) = (Look::default(), nova_shell_ui::LockLook::default());
        type Event = (u64, fn(&mut Look, Instant), fn(&mut nova_shell_ui::LockLook, Instant));
        let events: [Event; 3] =
            [(0, Look::wake, nova_shell_ui::LockLook::wake), (1_200, Look::shake, nova_shell_ui::LockLook::shake), (2_000, Look::wake, nova_shell_ui::LockLook::wake)];
        // Every 35 ms over 3 s, the events applied as their moment comes.
        for at in (0..3_000).step_by(35) {
            let now = t0 + ms(at);
            for (when, ours_do, shells_do) in events {
                if (at..at + 35).contains(&when) {
                    ours_do(&mut ours, t0 + ms(when));
                    shells_do(&mut shells, t0 + ms(when));
                }
            }
            for motion in [true, false] {
                assert_eq!(ours.caret(now, motion), shells.caret(now, motion), "the caret at {at} ms (motion {motion})");
                assert_eq!(ours.field(now, motion), shells.field(now, motion), "the field at {at} ms (motion {motion})");
                assert_eq!(ours.next_blink(now, motion), shells.next_blink(now, motion), "the next turn at {at} ms (motion {motion})");
            }
            assert_eq!((ours.awake(now), ours.moving(now), ours.next_rest(now)), (shells.awake(now), shells.moving(now), shells.next_rest(now)), "at {at} ms");
        }
        let mid = t0 + ms(1_200 + 100);
        assert!(shells.moving(mid) && shells.field(mid, true).0.abs() > 1.0, "the shell's field swings mid-shake");
        assert!(!shells.caret(t0 + ms(2_000 + 795), true), "and its caret is off mid-blink");
    }
}
