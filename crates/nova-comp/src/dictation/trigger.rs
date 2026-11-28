// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dictation trigger key binding and capture.

use serde::{Deserialize, Serialize};

const KEY_ESC: u32 = 1;
/// evdev codes of Ctrl, Shift, Alt and Meta, left and right.
const MODIFIERS: [u32; 8] = [29, 97, 42, 54, 56, 100, 125, 126];

/// Modifiers held at the moment of a key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
}

/// The key that drives dictation: an evdev code plus the modifiers of a
/// combination. No modifier flags means a bare key, recognised by code alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TriggerKey {
    pub code: u32,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
}

impl Default for TriggerKey {
    /// Right Meta (Command on Apple keyboards).
    fn default() -> Self {
        Self { code: 126, ctrl: false, alt: false, shift: false, logo: false }
    }
}

impl TriggerKey {
    fn mods(&self) -> Mods {
        Mods { ctrl: self.ctrl, alt: self.alt, shift: self.shift, logo: self.logo }
    }

    /// A bare key matches whatever else is held; a combination needs the exact
    /// set of modifiers.
    pub fn matches_press(&self, code: u32, mods: Mods) -> bool {
        code == self.code && (self.mods() == Mods::default() || self.mods() == mods)
    }

    /// A bare Ctrl, Shift, Alt or Meta: it may be the modifier of a shortcut.
    pub fn is_bare_modifier(&self) -> bool {
        self.mods() == Mods::default() && MODIFIERS.contains(&self.code)
    }

    /// Russian caption for the Settings screen, e.g. «Ctrl + D», «Правый ⌘».
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (on, name) in [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.logo, "⌘")] {
            if on {
                parts.push(name.into());
            }
        }
        parts.push(key_name(self.code));
        parts.join(" + ")
    }
}

fn key_name(code: u32) -> String {
    const ROWS: [(u32, &str); 4] = [(2, "1234567890"), (16, "QWERTYUIOP"), (30, "ASDFGHJKL"), (44, "ZXCVBNM")];
    let named = match code {
        29 => "Левый Ctrl",
        97 => "Правый Ctrl",
        42 => "Левый Shift",
        54 => "Правый Shift",
        56 => "Левый Alt",
        100 => "Правый Alt",
        125 => "Левый ⌘",
        126 => "Правый ⌘",
        57 => "Пробел",
        _ => "",
    };
    if !named.is_empty() {
        return named.into();
    }
    match code {
        59..=68 => return format!("F{}", code - 58),
        87 | 88 => return format!("F{}", code - 76),
        183..=194 => return format!("F{}", code - 170),
        _ => {}
    }
    for (first, keys) in ROWS {
        if let Some(c) = code.checked_sub(first).and_then(|i| keys.chars().nth(i as usize)) {
            return c.to_string();
        }
    }
    format!("Клавиша {code}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureOutcome {
    Done(TriggerKey),
    Cancelled,
}

/// «Press a key» in Settings: Esc cancels, a released modifier with nothing
/// else pressed gives the bare modifier, any other key gives itself plus the
/// modifiers held.
#[derive(Debug, Default)]
pub struct KeyCapture {
    candidate: Option<u32>,
}

impl KeyCapture {
    pub fn feed(&mut self, code: u32, pressed: bool, mods: Mods) -> Option<CaptureOutcome> {
        if !pressed {
            return (self.candidate == Some(code)).then(|| CaptureOutcome::Done(TriggerKey { code, ..TriggerKey::default() }));
        }
        if code == KEY_ESC {
            return Some(CaptureOutcome::Cancelled);
        }
        if MODIFIERS.contains(&code) {
            self.candidate = Some(code);
            return None;
        }
        Some(CaptureOutcome::Done(TriggerKey { code, ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, logo: mods.logo }))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    // evdev key codes used below
    const ESC: u32 = 1;
    const ENTER: u32 = 28;
    const LEFTCTRL: u32 = 29;
    const A: u32 = 30;
    const D: u32 = 32;
    const SPACE: u32 = 57;
    const F1: u32 = 59;
    const LEFTMETA: u32 = 125;
    const RIGHTMETA: u32 = 126;
    const F13: u32 = 183;

    fn mods(ctrl: bool, alt: bool, shift: bool, logo: bool) -> Mods {
        Mods { ctrl, alt, shift, logo }
    }

    fn none() -> Mods {
        mods(false, false, false, false)
    }

    fn key(code: u32) -> TriggerKey {
        TriggerKey { code, ctrl: false, alt: false, shift: false, logo: false }
    }

    fn is_done(out: &Option<CaptureOutcome>, expected: TriggerKey) -> bool {
        matches!(out, Some(CaptureOutcome::Done(k)) if *k == expected)
    }

    #[test]
    fn default_trigger_is_bare_right_meta() {
        assert_eq!(TriggerKey::default(), key(RIGHTMETA));
    }

    #[test]
    fn bare_modifier_matches_with_other_mods_held() {
        let t = TriggerKey::default();
        assert!(t.matches_press(RIGHTMETA, none()));
        assert!(t.matches_press(RIGHTMETA, mods(false, false, true, false)), "Shift held");
        assert!(t.matches_press(RIGHTMETA, mods(true, true, true, true)), "everything held");
        assert!(!t.matches_press(LEFTMETA, none()), "other code never matches");
        // A plain key without modifiers behaves the same way.
        let f13 = key(F13);
        assert!(f13.matches_press(F13, mods(true, false, false, false)));
        assert!(f13.matches_press(F13, none()));
        assert!(!f13.matches_press(F1, none()));
    }

    #[test]
    fn combo_requires_exact_mods() {
        let t = TriggerKey { code: D, ctrl: true, alt: false, shift: false, logo: false };
        assert!(t.matches_press(D, mods(true, false, false, false)));
        assert!(!t.matches_press(D, none()), "no modifiers");
        assert!(!t.matches_press(D, mods(true, false, true, false)), "extra Shift");
        assert!(!t.matches_press(D, mods(true, false, false, true)), "extra logo");
        assert!(!t.matches_press(D, mods(false, true, false, false)), "Alt instead of Ctrl");
        assert!(!t.matches_press(A, mods(true, false, false, false)), "other code");
        let logo_shift = TriggerKey { code: SPACE, ctrl: false, alt: false, shift: true, logo: true };
        assert!(logo_shift.matches_press(SPACE, mods(false, false, true, true)));
        assert!(!logo_shift.matches_press(SPACE, mods(false, false, false, true)));
    }

    #[test]
    fn capture_esc_cancels() {
        let mut c = KeyCapture::default();
        assert!(matches!(c.feed(ESC, true, none()), Some(CaptureOutcome::Cancelled)));
        let mut c = KeyCapture::default();
        assert!(c.feed(LEFTCTRL, true, none()).is_none());
        assert!(
            matches!(c.feed(ESC, true, mods(true, false, false, false)), Some(CaptureOutcome::Cancelled)),
            "Esc cancels even with a modifier held; Ctrl+Esc is not assigned"
        );
    }

    #[test]
    fn capture_released_modifier_gives_bare() {
        let mut c = KeyCapture::default();
        assert!(c.feed(ENTER, false, none()).is_none(), "stray release before any press");
        assert!(c.feed(RIGHTMETA, true, mods(false, false, false, true)).is_none(), "modifier press waits");
        let out = c.feed(RIGHTMETA, false, mods(false, false, false, true));
        assert!(is_done(&out, key(RIGHTMETA)), "bare modifier, its own logo flag not added");
    }

    #[test]
    fn capture_ctrl_d_gives_combo() {
        let mut c = KeyCapture::default();
        assert!(c.feed(LEFTCTRL, true, none()).is_none());
        let out = c.feed(D, true, mods(true, false, false, false));
        assert!(is_done(&out, TriggerKey { code: D, ctrl: true, alt: false, shift: false, logo: false }));
    }

    #[test]
    fn capture_plain_letter_accepted() {
        let mut c = KeyCapture::default();
        assert!(is_done(&c.feed(A, true, none()), key(A)), "any key except Esc, no safe list");
    }

    #[test]
    fn capture_f13_accepted() {
        let mut c = KeyCapture::default();
        assert!(is_done(&c.feed(F13, true, none()), key(F13)));
    }

    #[test]
    fn label_known_keys() {
        let l = key(RIGHTMETA).label().to_lowercase();
        assert!(l.contains("правый"), "126: {l}");
        let l = key(LEFTMETA).label().to_lowercase();
        assert!(l.contains("левый"), "125: {l}");
        let l = key(LEFTCTRL).label().to_lowercase();
        assert!(l.contains("левый") && l.contains("ctrl"), "29: {l}");
        assert_eq!(key(F1).label(), "F1");
        assert_eq!(key(A).label(), "A");
        let l = key(SPACE).label().to_lowercase();
        assert!(l.contains("пробел"), "57: {l}");
        for code in [RIGHTMETA, LEFTMETA, LEFTCTRL, F1, A, SPACE] {
            assert!(!key(code).label().starts_with("Клавиша"), "{code} is in the table");
        }
    }

    #[test]
    fn label_unknown_falls_back() {
        assert_eq!(key(240).label(), "Клавиша 240");
        assert_eq!(key(0x2ff).label(), "Клавиша 767");
    }
}
