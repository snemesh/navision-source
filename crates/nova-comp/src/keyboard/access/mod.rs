// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How key presses count — Settings → Клавиатура → «Залипание и повторы»,
//! macOS «Универсальный доступ → Клавиатура», XKB AccessX: a filter every
//! key of a keyboard device passes first, before the shell, the lock, the
//! password dialog and xkb ([`crate::input`]'s `device_key`), so it works
//! the same everywhere — in windows, games, under the lock.
//!
//! The order is mutter's (`meta_keyboard_a11y_process_event`): five Shifts
//! ([`toggle`]) see the physical keys, then bounce keys ([`bounce`]) drop
//! chatter, slow keys ([`slow`]) hold a press until it has lasted, and
//! sticky keys ([`sticky`]) turn modifiers tapped one after another into a
//! chord. Each step is pure (keys and times in, keys out); [`live`] is
//! the state the compositor keeps, and the thin adapter around it is the
//! key path's (`input/device_key.rs`: the timer, the sounds, the
//! indicator) and the keyboard page's (`settings_page/keyboard.rs`: the
//! switches, the sliders, the repeat given to clients). With every switch
//! off a key goes straight through and nothing is kept.

mod bounce;
mod live;
pub(crate) mod prefs;
mod slow;
pub(crate) mod sticky;
mod toggle;

pub use live::Access;
use prefs::KeyPrefs;

/// What a key event (or the slow keys' timer) turned into.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Out {
    /// Keys to pass on, in order: (evdev, pressed).
    pub keys: Vec<(u32, bool)>,
    /// Sounds to play.
    pub cues: Vec<Cue>,
    /// Five Shifts switched sticky keys to this.
    pub sticky_now: Option<bool>,
}

/// A sound of the filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// A modifier latched, locked or let go.
    Sticky,
    /// A key went down and waits; a waiting key counted.
    SlowPress,
    SlowTaken,
    /// Sticky keys came on, went off.
    On,
    Off,
}

/// The filter's state.
#[derive(Debug, Default)]
pub struct KeyAccess {
    five: toggle::FiveShifts,
    bounce: bounce::Bounce,
    slow: slow::Slow,
    sticky: sticky::Sticky,
    /// Releases to drop: their presses were never passed on.
    eaten: Vec<u32>,
}

impl KeyAccess {
    /// A physical key at `time` ms of the input clock.
    pub fn key(&mut self, evdev: u32, pressed: bool, time: u32, p: &KeyPrefs) -> Out {
        let mut out = Out::default();
        if p.access.sticky_shift5 && self.five.key(evdev, pressed) {
            let on = !p.access.sticky;
            out.cues.push(if on { Cue::On } else { Cue::Off });
            out.sticky_now = Some(on);
            if !on {
                self.sticky_off(&mut out);
            }
        }
        if !pressed {
            let before = self.eaten.len();
            self.eaten.retain(|k| *k != evdev);
            if self.eaten.len() != before {
                return out;
            }
        }
        if p.access.bounce && bounce::Verdict::Drop == self.bounce.key(evdev, pressed, time, p.access.bounce_interval) {
            return out;
        }
        // Releases always pass slow keys: one that waited when they went
        // off is dropped there.
        let keys = if p.access.slow || !pressed {
            let s = self.slow.key(evdev, pressed, time, p.access.slow_delay);
            if s.pressed && p.access.slow_sound {
                out.cues.push(Cue::SlowPress);
            }
            s.keys
        } else {
            vec![(evdev, pressed)]
        };
        let sticky = p.access.sticky && out.sticky_now != Some(false);
        self.after_slow(keys, sticky, p, &mut out);
        out
    }

    /// The clock reached `now`: the slow keys held long enough count.
    pub fn tick(&mut self, now: u32, p: &KeyPrefs) -> Out {
        let mut out = Out::default();
        let s = self.slow.tick(now);
        if s.taken > 0 && p.access.slow_sound {
            out.cues.push(Cue::SlowTaken);
        }
        self.after_slow(s.keys, p.access.sticky, p, &mut out);
        out
    }

    /// When the slow keys' timer is due, `now` being `now`: only while a key waits.
    pub fn deadline(&self, now: u32) -> Option<u32> {
        self.slow.deadline(now)
    }

    fn after_slow(&mut self, keys: Vec<(u32, bool)>, sticky: bool, p: &KeyPrefs, out: &mut Out) {
        for (key, pressed) in keys {
            if sticky {
                let s = self.sticky.key(key, pressed, p.access.sticky_lock);
                if s.tapped && p.access.sticky_sound {
                    out.cues.push(Cue::Sticky);
                }
                out.keys.extend(s.keys);
            } else {
                out.keys.push((key, pressed));
            }
        }
    }

    fn sticky_off(&mut self, out: &mut Out) {
        let (keys, eaten) = self.sticky.off();
        out.keys.extend(keys);
        self.eaten.extend(eaten);
    }

    /// A switch went off in Settings: what it kept goes.
    pub fn settings_changed(&mut self, p: &KeyPrefs) -> Vec<(u32, bool)> {
        let mut out = Out::default();
        if !p.access.sticky {
            self.sticky_off(&mut out);
        }
        if !p.access.slow {
            self.slow.off();
        }
        out.keys
    }

    /// The stuck modifiers, for the indicator: (kind, locked).
    pub fn stuck(&self) -> Vec<(sticky::Kind, bool)> {
        self.sticky.shown()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIFT: u32 = 42;
    const A: u32 = 30;

    fn prefs(f: impl FnOnce(&mut KeyPrefs)) -> KeyPrefs {
        let mut p = KeyPrefs::default();
        f(&mut p);
        p
    }

    #[test]
    fn with_everything_off_a_key_goes_straight_through() {
        let mut k = KeyAccess::default();
        let p = KeyPrefs::default();
        for (key, down, t) in [(A, true, 0), (A, false, 10), (A, true, 20), (SHIFT, true, 30), (SHIFT, false, 40)] {
            assert_eq!(k.key(key, down, t, &p), Out { keys: vec![(key, down)], ..Default::default() });
        }
        assert_eq!(k.deadline(40), None, "no timer");
    }

    #[test]
    fn five_shifts_switch_sticky_keys_on_and_off() {
        let mut k = KeyAccess::default();
        let mut p = KeyPrefs::default();
        let mut last = Out::default();
        for t in 0..5 {
            k.key(SHIFT, true, t * 100, &p);
            last = k.key(SHIFT, false, t * 100 + 50, &p);
        }
        assert_eq!((last.sticky_now, last.cues.as_slice()), (Some(true), &[Cue::On][..]));
        p.access.sticky = true;
        // On: Shift latches now.
        assert_eq!(k.key(SHIFT, true, 1000, &p).keys, vec![(SHIFT, true)]);
        assert!(k.key(SHIFT, false, 1050, &p).keys.is_empty());
        for t in 1..4 {
            k.key(SHIFT, true, 1000 + t * 100, &p);
            k.key(SHIFT, false, 1050 + t * 100, &p);
        }
        // The fifth (the first latched, the second locked, the third let
        // go, the fourth latched again): going off lets it go.
        let off = k.key(SHIFT, true, 1500, &p);
        assert!(off.keys.is_empty(), "already down");
        let off = k.key(SHIFT, false, 1550, &p);
        assert_eq!(off.sticky_now, Some(false));
        assert_eq!(off.keys, vec![(SHIFT, false)], "nothing is left held: {off:?}");
        assert!(k.stuck().is_empty());
    }

    #[test]
    fn a_slow_key_then_sticks() {
        let mut k = KeyAccess::default();
        let p = prefs(|p| {
            p.access.slow = true;
            p.access.sticky = true;
        });
        let out = k.key(SHIFT, true, 0, &p);
        assert_eq!((out.keys.len(), out.cues.as_slice()), (0, &[Cue::SlowPress][..]));
        let out = k.tick(300, &p);
        assert_eq!((out.keys.as_slice(), out.cues.as_slice()), (&[(SHIFT, true)][..], &[Cue::SlowTaken][..]));
        assert_eq!(k.key(SHIFT, false, 400, &p).cues, vec![Cue::Sticky], "a tap: it latched");
        k.key(A, true, 500, &p);
        assert!(k.key(A, false, 550, &p).keys.is_empty(), "a brief touch: not typed, the latch waits");
        k.key(A, true, 600, &p);
        assert_eq!(k.tick(900, &p).keys, vec![(A, true)]);
        assert_eq!(k.key(A, false, 950, &p).keys, vec![(A, false), (SHIFT, false)]);
    }

    #[test]
    fn bounces_are_dropped_before_slow_keys_see_them() {
        let mut k = KeyAccess::default();
        let p = prefs(|p| p.access.bounce = true);
        k.key(A, true, 0, &p);
        k.key(A, false, 50, &p);
        assert!(k.key(A, true, 100, &p).keys.is_empty());
        assert!(k.key(A, false, 110, &p).keys.is_empty());
        assert_eq!(k.key(A, true, 600, &p).keys, vec![(A, true)]);
    }

    #[test]
    fn switching_off_in_settings_lets_go_what_was_kept() {
        let mut k = KeyAccess::default();
        let mut p = prefs(|p| p.access.sticky = true);
        k.key(SHIFT, true, 0, &p);
        k.key(SHIFT, false, 10, &p);
        p.access.sticky = false;
        assert_eq!(k.settings_changed(&p), vec![(SHIFT, false)]);
        assert!(k.stuck().is_empty());
    }
}
