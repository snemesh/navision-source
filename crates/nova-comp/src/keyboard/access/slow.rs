// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Slow keys (XKB AccessX SlowKeys, macOS «Медленные клавиши»): a key
//! counts only once it has been held for the delay; let go sooner, it never
//! happened. As mutter has it (`start_slow_keys`, `trigger_slow_keys`,
//! `stop_slow_keys` in `meta-keyboard-a11y.c`): the press waits, the
//! release of a waiting key drops it, and its release after it was taken
//! goes on as usual.
//!
//! Pure: times in, the next deadline out. The caller arms one timer for
//! [`Slow::deadline`] only while a key waits: nothing ticks in idle.

/// A key held and not taken yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Waiting {
    key: u32,
    /// When it counts (ms, the input clock).
    at: u32,
}

/// What a key event or the timer becomes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Out {
    /// Keys to pass on: (evdev, pressed).
    pub keys: Vec<(u32, bool)>,
    /// A key went down and waits («звук нажатия»).
    pub pressed: bool,
    /// Keys held long enough («звук срабатывания»).
    pub taken: usize,
}

#[derive(Debug, Default)]
pub struct Slow {
    waiting: Vec<Waiting>,
    /// Keys that waited when slow keys went off: their release is theirs too.
    dropped: Vec<u32>,
}

/// `a` is at or after `b` on a wrapping millisecond clock.
fn reached(now: u32, at: u32) -> bool {
    now.wrapping_sub(at) < u32::MAX / 2
}

impl Slow {
    /// A key at `time` ms; `delay`: how long it must be held.
    pub fn key(&mut self, evdev: u32, pressed: bool, time: u32, delay: u32) -> Out {
        let mut out = Out::default();
        if pressed {
            // A second press of a key that waits (a device without its
            // release): it keeps its first moment.
            if !self.waiting.iter().any(|w| w.key == evdev) {
                self.waiting.push(Waiting { key: evdev, at: time.wrapping_add(delay) });
                out.pressed = true;
            }
            return out;
        }
        let before = self.waiting.len() + self.dropped.len();
        self.waiting.retain(|w| w.key != evdev);
        self.dropped.retain(|k| *k != evdev);
        if self.waiting.len() + self.dropped.len() == before {
            out.keys.push((evdev, false));
        }
        out
    }

    /// The clock reached `now`: keys held long enough count.
    pub fn tick(&mut self, now: u32) -> Out {
        let mut out = Out::default();
        self.waiting.retain(|w| {
            if reached(now, w.at) {
                out.keys.push((w.key, true));
                out.taken += 1;
                false
            } else {
                true
            }
        });
        out
    }

    /// When the next waiting key counts, if one waits.
    pub fn deadline(&self, now: u32) -> Option<u32> {
        self.waiting.iter().map(|w| if reached(now, w.at) { 0 } else { w.at.wrapping_sub(now) }).min()
    }

    /// Slow keys go off: what waits is dropped, never typed, and so is
    /// its release.
    pub fn off(&mut self) {
        self.dropped.extend(self.waiting.drain(..).map(|w| w.key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 30;
    const B: u32 = 48;

    #[test]
    fn a_key_counts_once_held_for_the_delay() {
        let mut s = Slow::default();
        let out = s.key(A, true, 1000, 300);
        assert!(out.keys.is_empty() && out.pressed, "it waits");
        assert_eq!(s.deadline(1000), Some(300));
        assert!(s.tick(1299).keys.is_empty(), "not yet");
        let out = s.tick(1300);
        assert_eq!((out.keys, out.taken), (vec![(A, true)], 1));
        assert_eq!(s.deadline(1300), None, "nothing waits: no timer");
        assert_eq!(s.key(A, false, 1500, 300).keys, vec![(A, false)], "its release goes on");
    }

    #[test]
    fn a_brief_touch_never_happened() {
        let mut s = Slow::default();
        s.key(A, true, 1000, 300);
        assert!(s.key(A, false, 1100, 300).keys.is_empty(), "neither press nor release");
        assert!(s.tick(2000).keys.is_empty());
        assert_eq!(s.deadline(2000), None);
    }

    #[test]
    fn keys_wait_each_for_its_own_moment() {
        let mut s = Slow::default();
        s.key(A, true, 1000, 300);
        s.key(B, true, 1100, 300);
        assert_eq!(s.deadline(1200), Some(100));
        assert_eq!(s.tick(1300).keys, vec![(A, true)]);
        assert_eq!(s.deadline(1300), Some(100));
        assert_eq!(s.tick(1400).keys, vec![(B, true)]);
    }

    #[test]
    fn the_clock_may_wrap() {
        let mut s = Slow::default();
        s.key(A, true, u32::MAX - 100, 300);
        assert_eq!(s.deadline(u32::MAX - 100), Some(300));
        assert!(s.tick(u32::MAX).keys.is_empty());
        assert_eq!(s.tick(199).keys, vec![(A, true)]);
    }

    #[test]
    fn a_late_timer_takes_the_key_at_once() {
        let mut s = Slow::default();
        s.key(A, true, 1000, 300);
        assert_eq!(s.deadline(5000), Some(0), "already due");
        s.off();
        assert_eq!(s.deadline(5000), None);
        assert!(s.key(A, false, 5000, 300).keys.is_empty(), "dropped, and its release with it");
        assert_eq!(s.key(A, false, 5100, 300).keys, vec![(A, false)], "once");
    }
}
