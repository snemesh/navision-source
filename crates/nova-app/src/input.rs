// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Input as apps see it: keys by meaning in the compositor's layout,
//! modifiers, and click counts.

use smithay_client_toolkit::seat::keyboard::{Keysym, Modifiers};

/// Two presses closer than this (and [`CLICK_SLOP`]) make a double click.
pub const DOUBLE_CLICK_MS: u32 = 400;
/// How far (logical px) the pointer may move between the presses of a
/// double click, or while pressed before a press becomes a drag.
pub const CLICK_SLOP: f32 = 5.0;

/// A key by what it means; letters and other characters come as `Char` in
/// the layout the compositor set (Russian letters on a Russian layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Backspace,
    Delete,
    Tab,
    Escape,
    Space,
    /// F1…F12.
    F(u8),
    Char(char),
    /// Anything else (modifiers, media keys).
    Other,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Mods {
    /// Ctrl or Super, the command key of shortcuts. In macOS mode the
    /// compositor sends ⌘ shortcuts as Ctrl.
    pub fn cmd(&self) -> bool {
        self.ctrl || self.logo
    }
}

impl From<Modifiers> for Mods {
    fn from(m: Modifiers) -> Self {
        Self { ctrl: m.ctrl, shift: m.shift, alt: m.alt, logo: m.logo }
    }
}

/// A key press, or its repeat while held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub mods: Mods,
    /// What the key types with the modifiers held, if anything printable.
    pub text: Option<String>,
    pub repeat: bool,
}

/// The key a keysym means.
pub fn key_of(sym: Keysym) -> Key {
    let raw = sym.raw();
    if (Keysym::F1.raw()..=Keysym::F12.raw()).contains(&raw) {
        return Key::F((raw - Keysym::F1.raw() + 1) as u8);
    }
    match sym {
        Keysym::Up | Keysym::KP_Up => Key::Up,
        Keysym::Down | Keysym::KP_Down => Key::Down,
        Keysym::Left | Keysym::KP_Left => Key::Left,
        Keysym::Right | Keysym::KP_Right => Key::Right,
        Keysym::Home | Keysym::KP_Home => Key::Home,
        Keysym::End | Keysym::KP_End => Key::End,
        Keysym::Page_Up | Keysym::KP_Page_Up => Key::PageUp,
        Keysym::Page_Down | Keysym::KP_Page_Down => Key::PageDown,
        Keysym::Return | Keysym::KP_Enter | Keysym::ISO_Enter => Key::Enter,
        Keysym::BackSpace => Key::Backspace,
        Keysym::Delete | Keysym::KP_Delete => Key::Delete,
        Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::KP_Tab => Key::Tab,
        Keysym::Escape => Key::Escape,
        Keysym::space | Keysym::KP_Space => Key::Space,
        _ => sym.key_char().filter(|c| !c.is_control()).map_or(Key::Other, Key::Char),
    }
}

/// The key as a text field ([`nova_edit`]) takes it; None for keys fields
/// leave to the app (Tab, Page Up, F-keys). Space types a space.
pub fn edit_key(k: &KeyEvent) -> Option<(nova_edit::Key, nova_edit::Mods)> {
    use nova_edit::Key as E;
    let key = match k.key {
        Key::Left => E::Left,
        Key::Right => E::Right,
        Key::Up => E::Up,
        Key::Down => E::Down,
        Key::Home => E::Home,
        Key::End => E::End,
        Key::Backspace => E::Backspace,
        Key::Delete => E::Delete,
        Key::Enter => E::Enter,
        Key::Escape => E::Escape,
        Key::Space => E::Char(' '),
        Key::Char(c) => E::Char(c),
        Key::PageUp | Key::PageDown | Key::Tab | Key::F(_) | Key::Other => return None,
    };
    Some((key, nova_edit::Mods { cmd: k.mods.cmd(), alt: k.mods.alt, shift: k.mods.shift }))
}

/// Text a key types: nothing for control characters (Ctrl+H is not "\x08").
pub fn typed(utf8: Option<String>) -> Option<String> {
    utf8.filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
}

/// Counts presses of one button at about one spot in quick succession:
/// 1 for a click, 2 for a double click, 3…
#[derive(Debug, Default)]
pub struct Clicks {
    last: Option<Click>,
}

#[derive(Debug, Clone, Copy)]
struct Click {
    button: u32,
    pos: (f32, f32),
    time: u32,
    count: u32,
}

impl Clicks {
    /// A press of `button` at `pos` (logical px) at `time` (ms): its count.
    pub fn press(&mut self, button: u32, pos: (f32, f32), time: u32) -> u32 {
        let count = match self.last {
            Some(c) if c.button == button && time.wrapping_sub(c.time) < DOUBLE_CLICK_MS && near(c.pos, pos) => c.count + 1,
            _ => 1,
        };
        self.last = Some(Click { button, pos, time, count });
        count
    }
}

/// Within [`CLICK_SLOP`] of each other.
pub fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) < CLICK_SLOP
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_by_meaning() {
        assert_eq!(key_of(Keysym::Up), Key::Up);
        assert_eq!(key_of(Keysym::KP_Enter), Key::Enter);
        assert_eq!(key_of(Keysym::ISO_Left_Tab), Key::Tab, "Shift+Tab is still Tab");
        assert_eq!(key_of(Keysym::F5), Key::F(5));
        assert_eq!(key_of(Keysym::space), Key::Space);
        assert_eq!(key_of(Keysym::a), Key::Char('a'));
        assert_eq!(key_of(Keysym::Cyrillic_er), Key::Char('р'), "the compositor's layout");
        assert_eq!(key_of(Keysym::Shift_L), Key::Other);
    }

    #[test]
    fn control_characters_type_nothing() {
        assert_eq!(typed(Some("\u{8}".into())), None);
        assert_eq!(typed(Some(String::new())), None);
        assert_eq!(typed(Some("ж".into())), Some("ж".into()));
        assert_eq!(typed(None), None);
    }

    #[test]
    fn double_clicks_are_quick_and_in_place() {
        let mut c = Clicks::default();
        assert_eq!(c.press(1, (10.0, 10.0), 1000), 1);
        assert_eq!(c.press(1, (12.0, 11.0), 1200), 2);
        assert_eq!(c.press(1, (12.0, 11.0), 1300), 3);
        assert_eq!(c.press(1, (40.0, 11.0), 1400), 1, "far away");
        assert_eq!(c.press(1, (40.0, 11.0), 1900), 1, "too late");
        assert_eq!(c.press(2, (40.0, 11.0), 2000), 1, "another button");
        assert_eq!(c.press(2, (40.0, 11.0), u32::MAX), 1);
        assert_eq!(c.press(2, (40.0, 11.0), 100), 2, "the clock wraps");
    }

    #[test]
    fn text_fields_get_editing_keys() {
        let ev = |key, mods| KeyEvent { key, mods, text: None, repeat: false };
        let super_shift = Mods { logo: true, shift: true, ..Mods::default() };
        let (key, mods) = edit_key(&ev(Key::Char('ф'), super_shift)).unwrap();
        assert_eq!((key, mods), (nova_edit::Key::Char('ф'), nova_edit::Mods { cmd: true, alt: false, shift: true }));
        assert_eq!(edit_key(&ev(Key::Space, Mods::default())).map(|k| k.0), Some(nova_edit::Key::Char(' ')));
        assert_eq!(edit_key(&ev(Key::Tab, Mods::default())), None, "the app's");
    }

    #[test]
    fn cmd_is_ctrl_or_super() {
        assert!(Mods { ctrl: true, ..Mods::default() }.cmd());
        assert!(Mods { logo: true, ..Mods::default() }.cmd());
        assert!(!Mods { alt: true, shift: true, ..Mods::default() }.cmd());
    }
}
