// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What each key types in every layout of the keymap, read from xkb once
//! per keymap: the switcher compares a word's readings in all of them.

use smithay::input::keyboard::xkb;

/// Evdev codes up to the end of the main block and the keypad.
const CODES: u32 = 128;
/// xkb keycodes are evdev codes + 8.
const XKB_OFFSET: u32 = 8;

pub struct KeyTable {
    /// Per evdev code, per layout: the character with no modifier, Shift,
    /// Caps Lock, and both.
    keys: Vec<Vec<[Option<char>; 4]>>,
    layouts: usize,
}

impl KeyTable {
    pub fn new(keymap: &xkb::Keymap) -> Self {
        let mask = |name: &str| match keymap.mod_get_index(name) {
            xkb::MOD_INVALID => 0,
            i => 1 << i,
        };
        let (shift, caps) = (mask(xkb::MOD_NAME_SHIFT), mask(xkb::MOD_NAME_CAPS));
        let layouts = keymap.num_layouts();
        let mut state = xkb::State::new(keymap);
        let mut keys = vec![vec![[None; 4]; layouts as usize]; CODES as usize];
        for layout in 0..layouts {
            for (i, (depressed, locked)) in [(0, 0), (shift, 0), (0, caps), (shift, caps)].into_iter().enumerate() {
                state.update_mask(depressed, 0, locked, 0, 0, layout);
                for code in 1..CODES {
                    let c = char::from_u32(state.key_get_utf32(xkb::Keycode::new(code + XKB_OFFSET)));
                    keys[code as usize][layout as usize][i] = c.filter(|c| !c.is_control());
                }
            }
        }
        Self { keys, layouts: layouts as usize }
    }

    pub fn layouts(&self) -> usize {
        self.layouts
    }

    /// What `code` types in each layout with Shift held or not and Caps
    /// Lock on or off; `None` for a key outside the table.
    pub fn chars(&self, code: u32, shift: bool, caps: bool) -> Option<Vec<Option<char>>> {
        let i = usize::from(shift) + 2 * usize::from(caps);
        Some(self.keys.get(code as usize)?.iter().map(|k| k[i]).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(layouts: &str) -> KeyTable {
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        KeyTable::new(&xkb::Keymap::new_from_names(&ctx, "", "", layouts, "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).expect("xkb data is installed"))
    }

    #[test]
    fn every_layout_of_a_key() {
        let t = table("us,ru");
        assert_eq!(t.layouts(), 2);
        // Q, ; and / of a US board.
        assert_eq!(t.chars(16, false, false), Some(vec![Some('q'), Some('й')]));
        assert_eq!(t.chars(16, true, false), Some(vec![Some('Q'), Some('Й')]));
        assert_eq!(t.chars(16, false, true), Some(vec![Some('Q'), Some('Й')]), "Caps Lock");
        assert_eq!(t.chars(16, true, true), Some(vec![Some('q'), Some('й')]));
        assert_eq!(t.chars(39, false, false), Some(vec![Some(';'), Some('ж')]));
        assert_eq!(t.chars(53, true, false), Some(vec![Some('?'), Some(',')]));
        // Space types a space, Enter and Shift nothing printable.
        assert_eq!(t.chars(57, false, false), Some(vec![Some(' '), Some(' ')]));
        assert_eq!(t.chars(28, false, false), Some(vec![None, None]));
        assert_eq!(t.chars(42, false, false), Some(vec![None, None]));
        assert_eq!(t.chars(400, false, false), None);
    }
}
