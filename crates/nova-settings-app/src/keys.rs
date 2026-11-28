// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keys of the Settings window: ⌘W closes it, and the rest goes to the
//! compositor for the field of the page that has the focus — the fields
//! are its (`nova-comp`'s `voice::page::fields`), so a key typed here
//! edits them exactly as one typed in the panel.

use nova_app::{Key as AppKey, KeyEvent};
use nova_settings::{KeyPress, PressKey};

/// What a key does here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Close,
    Field(KeyPress),
    None,
}

pub fn press(k: &KeyEvent) -> Key {
    let key = match k.key {
        AppKey::Escape => PressKey::Escape,
        AppKey::Backspace => PressKey::Backspace,
        AppKey::Delete => PressKey::Delete,
        AppKey::Enter => PressKey::Enter,
        AppKey::Home => PressKey::Home,
        AppKey::End => PressKey::End,
        AppKey::Up => PressKey::Up,
        AppKey::Down => PressKey::Down,
        AppKey::Left => PressKey::Left,
        AppKey::Right => PressKey::Right,
        AppKey::Space => PressKey::Char(' '),
        AppKey::Char(c) => PressKey::Char(c),
        AppKey::PageUp | AppKey::PageDown | AppKey::Tab | AppKey::F(_) | AppKey::Other => return Key::None,
    };
    if k.mods.cmd() && matches!(key, PressKey::Char('w' | 'W' | 'ц' | 'Ц')) {
        return Key::Close;
    }
    Key::Field(KeyPress { key, ctrl: k.mods.ctrl, logo: k.mods.logo, alt: k.mods.alt, shift: k.mods.shift })
}

/// A letter of dictated text, typed.
pub fn char_press(c: char) -> KeyPress {
    KeyPress { key: PressKey::Char(c), ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_app::Mods;

    fn key(key: AppKey, mods: Mods) -> KeyEvent {
        KeyEvent { key, mods, text: None, repeat: false }
    }

    #[test]
    fn command_w_closes_and_the_rest_goes_to_the_field() {
        let cmd = Mods { ctrl: true, ..Default::default() };
        assert_eq!(press(&key(AppKey::Char('w'), cmd)), Key::Close);
        assert_eq!(press(&key(AppKey::Char('ц'), cmd)), Key::Close, "in the Russian layout too");
        assert_eq!(press(&key(AppKey::Char('v'), cmd)), Key::Field(KeyPress { key: PressKey::Char('v'), ctrl: true, ..Default::default() }));
        assert_eq!(press(&key(AppKey::Left, Mods { alt: true, ..Default::default() })), Key::Field(KeyPress { key: PressKey::Left, alt: true, ..Default::default() }));
        assert_eq!(press(&key(AppKey::Tab, Mods::default())), Key::None);
    }
}
