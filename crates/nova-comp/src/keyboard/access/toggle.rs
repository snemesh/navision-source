// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Five presses of Shift turn sticky keys on and off, as on macOS and in
//! XKB AccessX. Counted as mutter counts them (`handle_enablekeys_press` /
//! `_release` in `meta-keyboard-a11y.c`): presses of Shift with no other
//! key between them; the fifth one's release switches. Mutter has no time
//! limit, and neither has this: any other key starts the count again, and
//! that is what keeps typing from switching it.

/// The count of Shift presses in a row.
#[derive(Debug, Default)]
pub struct FiveShifts {
    count: u8,
}

/// Presses that switch.
const PRESSES: u8 = 5;

fn is_shift(evdev: u32) -> bool {
    matches!(evdev, 42 | 54)
}

impl FiveShifts {
    /// A physical key: true when it is the fifth Shift going up.
    pub fn key(&mut self, evdev: u32, pressed: bool) -> bool {
        match (is_shift(evdev), pressed) {
            (true, true) => {
                self.count = self.count.saturating_add(1);
                false
            }
            (true, false) if self.count >= PRESSES => {
                self.count = 0;
                true
            }
            (true, false) => false,
            (false, true) => {
                self.count = 0;
                false
            }
            (false, false) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taps(f: &mut FiveShifts, n: usize, key: u32) -> Vec<bool> {
        (0..n).map(|_| { f.key(key, true); f.key(key, false) }).collect()
    }

    #[test]
    fn the_fifth_shift_switches_and_either_shift_counts() {
        let mut f = FiveShifts::default();
        assert_eq!(taps(&mut f, 4, 42), vec![false; 4]);
        assert!(taps(&mut f, 1, 54)[0], "the fifth, the right one");
        assert_eq!(taps(&mut f, 4, 42), vec![false; 4], "the count starts again");
    }

    #[test]
    fn another_key_between_starts_the_count_again() {
        let mut f = FiveShifts::default();
        taps(&mut f, 4, 42);
        taps(&mut f, 1, 30);
        assert_eq!(taps(&mut f, 4, 42), vec![false; 4]);
        assert!(taps(&mut f, 1, 42)[0]);
    }
}
