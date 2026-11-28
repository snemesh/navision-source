// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Bounce keys (XKB AccessX BounceKeys, macOS «Случайные повторы»): a key
//! pressed again sooner than the interval after it went up does not count —
//! a worn switch chattering, a shaking hand. As mutter has it
//! (`debounce_key`, `start_bounce_keys` in `meta-keyboard-a11y.c`): the
//! interval runs from the key's release, a press of the same key inside it
//! is dropped, and only the last key released is watched. Its release is
//! dropped with it, and starts the interval again, so chatter stays out
//! for as long as it lasts.
//!
//! Pure: no timer at all — the press compares its time with the release's.

/// What happens to a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// Dropped: a bounce.
    Drop,
}

#[derive(Debug, Default)]
pub struct Bounce {
    /// The last key let go, and when (ms of the input clock).
    last_up: Option<(u32, u32)>,
    /// A press that was dropped: its release goes with it.
    dropped: Vec<u32>,
}

impl Bounce {
    /// A key at `time`; `interval` ms.
    pub fn key(&mut self, evdev: u32, pressed: bool, time: u32, interval: u32) -> Verdict {
        if pressed {
            let bounced = self.last_up.is_some_and(|(k, at)| k == evdev && time.wrapping_sub(at) < interval);
            if bounced {
                self.dropped.push(evdev);
                return Verdict::Drop;
            }
            return Verdict::Pass;
        }
        self.last_up = Some((evdev, time));
        let before = self.dropped.len();
        self.dropped.retain(|k| *k != evdev);
        if self.dropped.len() == before { Verdict::Pass } else { Verdict::Drop }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 30;
    const B: u32 = 48;

    #[test]
    fn a_quick_second_press_of_the_same_key_is_dropped() {
        let mut b = Bounce::default();
        assert_eq!(b.key(A, true, 1000, 300), Verdict::Pass);
        assert_eq!(b.key(A, false, 1050, 300), Verdict::Pass);
        assert_eq!(b.key(A, true, 1100, 300), Verdict::Drop, "50 ms after its release");
        assert_eq!(b.key(A, false, 1120, 300), Verdict::Drop, "and its release");
        assert_eq!(b.key(A, true, 1300, 300), Verdict::Drop, "the chatter's release started it again");
        b.key(A, false, 1310, 300);
        assert_eq!(b.key(A, true, 1700, 300), Verdict::Pass, "past the interval");
    }

    #[test]
    fn another_key_is_never_held_back() {
        let mut b = Bounce::default();
        b.key(A, true, 1000, 300);
        b.key(A, false, 1050, 300);
        assert_eq!(b.key(B, true, 1060, 300), Verdict::Pass);
        b.key(B, false, 1070, 300);
        assert_eq!(b.key(A, true, 1080, 300), Verdict::Pass, "only the last key let go is watched");
    }

    #[test]
    fn the_clock_may_wrap() {
        let mut b = Bounce::default();
        b.key(A, false, u32::MAX - 10, 300);
        assert_eq!(b.key(A, true, 100, 300), Verdict::Drop);
        b.key(A, false, 100, 300);
        assert_eq!(b.key(A, true, 500, 300), Verdict::Pass);
    }
}
