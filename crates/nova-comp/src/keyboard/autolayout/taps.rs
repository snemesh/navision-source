// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A double tap of the left Shift alone: two short presses with no other
//! key between them, the second soon after the first. Measured on the
//! events' own times, so it needs no timer.

/// Evdev code of the left Shift.
pub const LEFT_SHIFT: u32 = 42;
/// Longest press that is a tap, and longest pause between the two taps.
const TAP_MS: u32 = 300;
const GAP_MS: u32 = 400;

#[derive(Debug, Default)]
pub struct Taps {
    /// When the left Shift went down, while it is held.
    down: Option<u32>,
    /// When the first tap ended.
    first: Option<u32>,
}

impl Taps {
    /// A key went down or up at `time` (ms): true when it ends a double tap.
    pub fn key(&mut self, code: u32, pressed: bool, time: u32) -> bool {
        if code != LEFT_SHIFT {
            if pressed {
                // Shift+letter, or anything else between the taps.
                *self = Self::default();
            }
            return false;
        }
        if pressed {
            if self.first.is_some_and(|t| time.wrapping_sub(t) > GAP_MS) {
                self.first = None;
            }
            self.down.get_or_insert(time);
            return false;
        }
        let Some(down) = self.down.take() else { return false };
        if time.wrapping_sub(down) > TAP_MS {
            self.first = None;
            return false;
        }
        if self.first.take().is_some() {
            return true;
        }
        self.first = Some(time);
        false
    }

    /// A click or a key the compositor kept: no tap goes on across it.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taps(events: &[(u32, bool, u32)]) -> Vec<bool> {
        let mut t = Taps::default();
        events.iter().map(|&(c, p, ms)| t.key(c, p, ms)).collect()
    }

    const S: u32 = LEFT_SHIFT;

    #[test]
    fn two_quick_taps() {
        assert_eq!(taps(&[(S, true, 0), (S, false, 80), (S, true, 200), (S, false, 260)]), [false, false, false, true]);
        // A third tap starts over.
        let mut t = Taps::default();
        for (p, ms) in [(true, 0), (false, 50), (true, 100), (false, 150)] {
            t.key(S, p, ms);
        }
        assert!(!t.key(S, true, 200) && !t.key(S, false, 250));
    }

    #[test]
    fn not_a_double_tap() {
        // Too slow between the taps.
        assert_eq!(taps(&[(S, true, 0), (S, false, 80), (S, true, 600), (S, false, 660)]), [false; 4]);
        // Held too long.
        assert_eq!(taps(&[(S, true, 0), (S, false, 80), (S, true, 200), (S, false, 700)]), [false; 4]);
        // Shift+A between.
        assert_eq!(taps(&[(S, true, 0), (30, true, 40), (30, false, 60), (S, false, 80), (S, true, 200), (S, false, 260)]), [false; 6]);
        // The right Shift is another key.
        assert_eq!(taps(&[(S, true, 0), (S, false, 80), (54, true, 200), (54, false, 260)]), [false; 4]);
        // Releases of other keys do not count as keys between.
        assert_eq!(taps(&[(S, true, 0), (30, false, 10), (S, false, 80), (S, true, 200), (S, false, 260)]), [false, false, false, false, true]);
    }
}
