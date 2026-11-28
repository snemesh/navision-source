// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which physical keys the agent presses: a character becomes a key and
//! the modifier keys (Shift, AltGr) that give it in some layout of the
//! keymap, found by trying them on a scratch xkb state; a key name of a
//! combo (`ctrl`, `enter`, `f5`, `t`) becomes the evdev code of the key a
//! person presses for it on a QWERTY board. Pure: no seat, no Wayland.

use smithay::input::keyboard::xkb;

/// Evdev codes of the modifier keys the agent presses.
pub const LEFT_SHIFT: u32 = 42;
const LEFT_CTRL: u32 = 29;
const LEFT_ALT: u32 = 56;
const RIGHT_ALT: u32 = 100;
const LEFT_META: u32 = 125;

/// xkb keycodes are evdev codes + 8.
const XKB_OFFSET: u32 = 8;

/// How to type one character: in which layout, which key, and which
/// modifier keys to hold while it goes down (pressed in this order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharKey {
    pub layout: u32,
    pub code: u32,
    pub mods: Vec<u32>,
}

/// The key that types `c`: in the `active` layout if it has one, else in
/// the first other layout that does. `locked` is the keyboard's locked
/// modifiers (Caps Lock), so a capital letter under Caps Lock is a plain
/// press. `None` when no layout of `keymap` has the character.
pub fn char_key(keymap: &xkb::Keymap, active: u32, locked: xkb::ModMask, c: char) -> Option<CharKey> {
    let layouts = std::iter::once(active).chain((0..keymap.num_layouts()).filter(|&l| l != active));
    layouts.filter(|&l| l < keymap.num_layouts()).find_map(|layout| {
        let level3 = level3_key(keymap, layout);
        let mut sets: Vec<Vec<u32>> = vec![vec![], vec![LEFT_SHIFT]];
        if let Some(l3) = level3 {
            sets.push(vec![l3]);
            sets.push(vec![LEFT_SHIFT, l3]);
        }
        sets.into_iter().find_map(|mods| {
            let code = key_typing(keymap, layout, locked, &mods, c)?;
            Some(CharKey { layout, code, mods })
        })
    })
}

/// The first key that types `c` in `layout` with `mods` held.
fn key_typing(keymap: &xkb::Keymap, layout: u32, locked: xkb::ModMask, mods: &[u32], c: char) -> Option<u32> {
    let mut state = xkb::State::new(keymap);
    state.update_mask(0, 0, locked, 0, 0, layout);
    for m in mods {
        state.update_key(xkb::Keycode::new(m + XKB_OFFSET), xkb::KeyDirection::Down);
    }
    let (min, max) = (keymap.min_keycode().raw(), keymap.max_keycode().raw());
    (min..=max).find_map(|kc| {
        let code = kc.checked_sub(XKB_OFFSET)?;
        // Never a modifier: it would type nothing and stay meaningful.
        if [LEFT_SHIFT, LEFT_CTRL, LEFT_ALT, RIGHT_ALT, LEFT_META].contains(&code) {
            return None;
        }
        (state.key_get_utf32(xkb::Keycode::new(kc)) == c as u32).then_some(code)
    })
}

/// The key that shifts to the third level (AltGr) in `layout`, if any.
fn level3_key(keymap: &xkb::Keymap, layout: u32) -> Option<u32> {
    let level3 = xkb::Keysym::from(xkb::keysyms::KEY_ISO_Level3_Shift);
    let (min, max) = (keymap.min_keycode().raw(), keymap.max_keycode().raw());
    (min..=max).find_map(|kc| {
        let syms = keymap.key_get_syms_by_level(xkb::Keycode::new(kc), layout, 0);
        syms.contains(&level3).then(|| kc.checked_sub(XKB_OFFSET)).flatten()
    })
}

/// The evdev code of a key named in a combo, as `nova-motion` spells it
/// (lower case, `ctrl`/`super`/`escape`/`enter` normalised); letters and
/// digits are the keys of a US QWERTY board, as shortcuts are physical.
pub fn named_key(name: &str) -> Option<u32> {
    const ROWS: [(&str, u32); 4] = [("1234567890", 2), ("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)];
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        for (row, first) in ROWS {
            if let Some(i) = row.chars().position(|k| k == c.to_ascii_lowercase()) {
                return Some(first + i as u32);
            }
        }
        return punctuation(c);
    }
    let name: String = name.chars().filter(|c| !matches!(c, '_' | '-' | ' ')).collect::<String>().to_lowercase();
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return match n {
            1..=10 => Some(58 + n),
            11 => Some(87),
            12 => Some(88),
            13..=24 => Some(170 + n),
            _ => None,
        };
    }
    Some(match name.as_str() {
        "enter" | "return" => 28,
        "kpenter" => 96,
        "tab" => 15,
        "space" => 57,
        "escape" | "esc" => 1,
        "backspace" => 14,
        "delete" | "del" => 111,
        "insert" | "ins" => 110,
        "home" => 102,
        "end" => 107,
        "pageup" | "pgup" => 104,
        "pagedown" | "pgdn" => 109,
        "up" | "arrowup" => 103,
        "down" | "arrowdown" => 108,
        "left" | "arrowleft" => 105,
        "right" | "arrowright" => 106,
        "ctrl" | "control" | "lctrl" => LEFT_CTRL,
        "rctrl" => 97,
        "shift" | "lshift" => LEFT_SHIFT,
        "rshift" => 54,
        "alt" | "lalt" => LEFT_ALT,
        "altgr" | "ralt" => RIGHT_ALT,
        "super" | "lsuper" => LEFT_META,
        "rsuper" => 126,
        "menu" | "compose" => 127,
        "capslock" => 58,
        "numlock" => 69,
        "scrolllock" => 70,
        "print" | "printscreen" | "prtsc" => 99,
        "pause" => 119,
        "minus" => 12,
        "equal" | "plus" => 13,
        "comma" => 51,
        "period" | "dot" => 52,
        "slash" => 53,
        "semicolon" => 39,
        "apostrophe" | "quote" => 40,
        "bracketleft" => 26,
        "bracketright" => 27,
        "backslash" => 43,
        "grave" | "backtick" => 41,
        "volumeup" => 115,
        "volumedown" => 114,
        "mute" => 113,
        "brightnessdown" => 224,
        "brightnessup" => 225,
        "previoussong" | "prevsong" => 165,
        "playpause" => 164,
        "nextsong" => 163,
        // An Apple keyboard's F3–F6 ([`crate::keyboard::top_row`]).
        "missioncontrol" | "scale" => 120,
        "search" => 217,
        "micmute" => 248,
        "sleep" => 142,
        _ => return None,
    })
}

/// A punctuation key of a US board by the character on it.
fn punctuation(c: char) -> Option<u32> {
    Some(match c {
        '-' => 12,
        '=' | '+' => 13,
        '[' => 26,
        ']' => 27,
        ';' => 39,
        '\'' => 40,
        '`' => 41,
        '\\' => 43,
        ',' => 51,
        '.' => 52,
        '/' => 53,
        ' ' => 57,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap(layouts: &str) -> xkb::Keymap {
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_names(&ctx, "", "", layouts, "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).expect("xkb data is installed")
    }

    fn key(code: u32, mods: &[u32], layout: u32) -> Option<CharKey> {
        Some(CharKey { layout, code, mods: mods.to_vec() })
    }

    #[test]
    fn latin_and_cyrillic_in_us_and_ru() {
        let km = keymap("us,ru");
        // Plain and shifted on the active layout.
        assert_eq!(char_key(&km, 0, 0, 'a'), key(30, &[], 0));
        assert_eq!(char_key(&km, 0, 0, 'A'), key(30, &[LEFT_SHIFT], 0));
        assert_eq!(char_key(&km, 0, 0, '1'), key(2, &[], 0));
        assert_eq!(char_key(&km, 0, 0, '!'), key(2, &[LEFT_SHIFT], 0));
        assert_eq!(char_key(&km, 0, 0, ' '), key(57, &[], 0));
        assert_eq!(char_key(&km, 0, 0, '@'), key(3, &[LEFT_SHIFT], 0));
        // Cyrillic is only in the second layout.
        assert_eq!(char_key(&km, 0, 0, 'ф'), key(30, &[], 1));
        assert_eq!(char_key(&km, 0, 0, 'Ж'), key(39, &[LEFT_SHIFT], 1));
        assert_eq!(char_key(&km, 0, 0, 'ё'), key(41, &[], 1));
        // Digits stay on the active layout; `"` is Shift+2 in ru, Shift+' in us.
        assert_eq!(char_key(&km, 1, 0, '1'), key(2, &[], 1));
        assert_eq!(char_key(&km, 1, 0, '"'), key(3, &[LEFT_SHIFT], 1));
        assert_eq!(char_key(&km, 0, 0, '"'), key(40, &[LEFT_SHIFT], 0));
        // Latin from ru goes back to us.
        assert_eq!(char_key(&km, 1, 0, 'q'), key(16, &[], 0));
    }

    #[test]
    fn caps_lock_and_missing_characters() {
        let km = keymap("us,ru");
        let caps = 1 << km.mod_get_index(xkb::MOD_NAME_CAPS);
        assert_eq!(char_key(&km, 0, caps, 'A'), key(30, &[], 0), "Caps Lock gives the capital");
        assert_eq!(char_key(&km, 0, caps, 'a'), key(30, &[LEFT_SHIFT], 0));
        assert_eq!(char_key(&km, 0, 0, '中'), None);
        assert_eq!(char_key(&km, 0, 0, 'ß'), None, "no German layout");
    }

    #[test]
    fn altgr_level_three() {
        let km = keymap("de");
        let altgr = level3_key(&km, 0).expect("German has AltGr");
        assert_eq!(char_key(&km, 0, 0, '@'), key(16, &[altgr], 0), "AltGr+Q");
        assert_eq!(char_key(&km, 0, 0, 'ß'), key(12, &[], 0));
    }

    #[test]
    fn named_keys_are_physical() {
        assert_eq!(named_key("t"), Some(20));
        assert_eq!(named_key("T"), Some(20));
        assert_eq!(named_key("ctrl"), Some(LEFT_CTRL));
        assert_eq!(named_key("super"), Some(LEFT_META));
        assert_eq!(named_key("enter"), Some(28));
        assert_eq!(named_key("f5"), Some(63));
        assert_eq!(named_key("f12"), Some(88));
        assert_eq!(named_key("page_down"), Some(109));
        assert_eq!(named_key("0"), Some(11));
        assert_eq!(named_key("/"), Some(53));
        assert_eq!(named_key("escape"), Some(1));
        assert_eq!(named_key("hyper"), None);
        assert_eq!(named_key("f99"), None);
    }
}
