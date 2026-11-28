// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's keys as the server's keyboard: winit's physical key codes
//! (the place of the key, not its letter, the same on every OS) to Linux
//! evdev codes. The server's own keymap makes letters of them, so the
//! layout the person picked in NovaOS is the one that types, whatever the
//! Mac's is. ⌘ is the server's Super (NovaOS's shortcuts are ⌘-based), ⌥
//! its Alt, ⌃ its Ctrl.

use nova_remote_protocol::Key;
use winit::keyboard::KeyCode;

/// The evdev code of `code`; `None` for a key the server has no use for.
pub fn evdev(code: KeyCode) -> Option<Key> {
    use KeyCode::*;
    let n = match code {
        Escape => 1,
        Digit1 => 2,
        Digit2 => 3,
        Digit3 => 4,
        Digit4 => 5,
        Digit5 => 6,
        Digit6 => 7,
        Digit7 => 8,
        Digit8 => 9,
        Digit9 => 10,
        Digit0 => 11,
        Minus => 12,
        Equal => 13,
        Backspace => 14,
        Tab => 15,
        KeyQ => 16,
        KeyW => 17,
        KeyE => 18,
        KeyR => 19,
        KeyT => 20,
        KeyY => 21,
        KeyU => 22,
        KeyI => 23,
        KeyO => 24,
        KeyP => 25,
        BracketLeft => 26,
        BracketRight => 27,
        Enter => 28,
        ControlLeft => 29,
        KeyA => 30,
        KeyS => 31,
        KeyD => 32,
        KeyF => 33,
        KeyG => 34,
        KeyH => 35,
        KeyJ => 36,
        KeyK => 37,
        KeyL => 38,
        Semicolon => 39,
        Quote => 40,
        Backquote => 41,
        ShiftLeft => 42,
        Backslash => 43,
        KeyZ => 44,
        KeyX => 45,
        KeyC => 46,
        KeyV => 47,
        KeyB => 48,
        KeyN => 49,
        KeyM => 50,
        Comma => 51,
        Period => 52,
        Slash => 53,
        ShiftRight => 54,
        NumpadMultiply => 55,
        AltLeft => 56,
        Space => 57,
        CapsLock => 58,
        F1 => 59,
        F2 => 60,
        F3 => 61,
        F4 => 62,
        F5 => 63,
        F6 => 64,
        F7 => 65,
        F8 => 66,
        F9 => 67,
        F10 => 68,
        NumLock => 69,
        ScrollLock => 70,
        Numpad7 => 71,
        Numpad8 => 72,
        Numpad9 => 73,
        NumpadSubtract => 74,
        Numpad4 => 75,
        Numpad5 => 76,
        Numpad6 => 77,
        NumpadAdd => 78,
        Numpad1 => 79,
        Numpad2 => 80,
        Numpad3 => 81,
        Numpad0 => 82,
        NumpadDecimal => 83,
        // The key left of Z on ISO keyboards (§ on a Mac's).
        IntlBackslash => 86,
        F11 => 87,
        F12 => 88,
        IntlRo => 89,
        NumpadEnter => 96,
        ControlRight => 97,
        NumpadDivide => 98,
        PrintScreen => 99,
        AltRight => 100,
        Home => 102,
        ArrowUp => 103,
        PageUp => 104,
        ArrowLeft => 105,
        ArrowRight => 106,
        End => 107,
        ArrowDown => 108,
        PageDown => 109,
        Insert => 110,
        Delete => 111,
        AudioVolumeMute => 113,
        AudioVolumeDown => 114,
        AudioVolumeUp => 115,
        Power => 116,
        NumpadEqual => 117,
        Pause => 119,
        NumpadComma => 121,
        Lang1 => 122,
        Lang2 => 123,
        IntlYen => 124,
        SuperLeft => 125,
        SuperRight => 126,
        ContextMenu => 127,
        MediaTrackNext => 163,
        MediaPlayPause => 164,
        MediaTrackPrevious => 165,
        MediaStop => 166,
        F13 => 183,
        F14 => 184,
        F15 => 185,
        F16 => 186,
        F17 => 187,
        F18 => 188,
        F19 => 189,
        F20 => 190,
        F21 => 191,
        F22 => 192,
        F23 => 193,
        F24 => 194,
        _ => return None,
    };
    Some(Key(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn letters_and_modifiers_land_where_linux_has_them() {
        assert_eq!(evdev(KeyCode::KeyA), Some(Key(30)));
        assert_eq!(evdev(KeyCode::SuperLeft), Some(Key(125)), "⌘ is Super");
        assert_eq!(evdev(KeyCode::AltLeft), Some(Key(56)), "⌥ is Alt");
        assert_eq!(evdev(KeyCode::Enter), Some(Key(28)));
        assert_eq!(evdev(KeyCode::ArrowDown), Some(Key(108)));
        assert_eq!(evdev(KeyCode::Fn), None, "the Mac's Fn stays on the Mac");
    }

    #[test]
    fn no_two_keys_share_a_code() {
        use KeyCode::*;
        let some = [
            Escape, Digit1, Digit0, Minus, Equal, Backspace, Tab, KeyQ, KeyP, BracketLeft, BracketRight, Enter, ControlLeft, KeyA,
            KeyL, Semicolon, Quote, Backquote, ShiftLeft, Backslash, KeyZ, KeyM, Comma, Period, Slash, ShiftRight, AltLeft, Space,
            CapsLock, F1, F10, F11, F12, IntlBackslash, ControlRight, AltRight, Home, End, PageUp, PageDown, ArrowUp, ArrowDown,
            ArrowLeft, ArrowRight, Insert, Delete, SuperLeft, SuperRight, ContextMenu, Numpad0, Numpad9, NumpadEnter, F13, F24,
        ];
        let codes: Vec<u32> = some.iter().map(|&k| evdev(k).unwrap().0).collect();
        assert_eq!(codes.iter().collect::<HashSet<_>>().len(), codes.len());
    }
}
