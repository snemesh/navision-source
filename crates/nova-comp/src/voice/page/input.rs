// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keys the Settings app sends for its page (`SettingsAction::Key`): the
//! Vox key or a field of Голос takes them as a field takes keys, and what
//! the field cannot do itself (the clipboard, Enter) runs as a shortcut;
//! with no field, Esc closes a menu and a monitor's mode on trial is kept
//! or given up. The clipboard is read on a thread; the text comes back
//! through the event loop.

use crate::frame::clock::Redraw;
use super::fields::Typed;
use crate::{input::Shortcut, state::NovaState};
use nova_edit::{Key, Mods};
use nova_settings::{KeyPress, PressKey};

impl NovaState {
    /// A key pressed in the Settings app: the field with the focus takes
    /// it as it takes one in the panel, and what it leaves runs at once.
    pub(crate) fn app_field_key(&mut self, press: KeyPress) {
        // «Проверить» of Клавиатура, while it has the keys.
        if !press.ctrl && !press.logo && crate::settings_page::keyboard::try_key(self, press.key) {
            return;
        }
        let (key, typed) = match press.key {
            PressKey::Escape => (Key::Escape, None),
            PressKey::Backspace => (Key::Backspace, None),
            PressKey::Delete => (Key::Delete, None),
            PressKey::Enter => (Key::Enter, None),
            PressKey::Home => (Key::Home, None),
            PressKey::End => (Key::End, None),
            PressKey::Up => (Key::Up, None),
            PressKey::Down => (Key::Down, None),
            PressKey::Left => (Key::Left, None),
            PressKey::Right => (Key::Right, None),
            PressKey::Char(c) => (Key::Char(c), Some(c)),
            PressKey::Other => return,
        };
        let m = Mods { cmd: press.ctrl || press.logo, alt: press.alt, shift: press.shift };
        if let Some(shortcut) = self.settings_field_key(key, typed, m) {
            return self.run_shortcut(shortcut);
        }
        // No field has it: Esc closes a role's, a monitor's or a sound's menu; while a monitor's mode
        // is on trial Enter keeps it, Esc goes back and Space flips.
        let plain = !m.cmd && !m.alt && !m.shift;
        match key {
            Key::Escape if self.shell.role_menu().is_some() => {
                *self.shell.role_menu_mut() = None;
                self.frame.redraw(Redraw::Voice);
            }
            Key::Escape if self.monitor_menu().is_some() => self.set_monitor_menu(None),
            Key::Escape if self.sounds.menu().is_some() => {
                self.sounds.set_menu(None);
                self.frame.redraw(Redraw::Voice);
            }
            _ if self.settings_shows(nova_shell_ui::SectionId::Sounds) && !m.cmd && !m.alt => {
                use crate::settings_page::sounds::LibraryKey as L;
                let lib = match key {
                    Key::Up => Some(L::Step(-1)),
                    Key::Down => Some(L::Step(1)),
                    Key::Char(' ') => Some(L::Again),
                    Key::Char('s' | 'S' | 'ы' | 'Ы') => Some(L::Star),
                    Key::Enter => Some(L::Give),
                    Key::Escape => Some(L::Close),
                    _ => None,
                };
                if lib.is_some_and(|k| crate::settings_page::sounds::library_key(self, k)) {
                    self.frame.redraw(Redraw::Settings);
                }
            }
            _ if plain && self.trial_on() && self.settings_shows(nova_shell_ui::SectionId::Monitors) => match key {
                Key::Enter => self.keep_output_mode(),
                Key::Escape => self.revert_output_mode(),
                Key::Char(' ') => self.flip_output_mode(),
                _ => {}
            },
            _ => {}
        }
    }

    /// `key` for the Vox key or a field of Голос, whichever has the focus;
    /// `None`: neither.
    fn settings_field_key(&mut self, key: Key, typed: Option<char>, m: Mods) -> Option<Shortcut> {
        if self.voice.editing {
            match key {
                Key::Escape => return Some(Shortcut::VoiceCancel),
                Key::Enter => return Some(Shortcut::VoiceSave),
                Key::Backspace => {
                    self.voice.key.pop();
                }
                // ⌘V in either layout.
                Key::Char('v' | 'V' | 'м' | 'М') if m.cmd => return Some(Shortcut::VoicePaste),
                _ => {
                    if !m.cmd && !m.alt {
                        if let Some(c) = typed.filter(|c| c.is_ascii_graphic()) {
                            if self.voice.key.len() < 4096 {
                                self.voice.key.push(c);
                            }
                        }
                    }
                }
            }
            self.frame.redraw(Redraw::Voice);
            return Some(Shortcut::VoiceNoop);
        }
        self.voice.page.fields.focus?;
        let outcome = self.voice.page.fields.key(key, m, typed);
        self.frame.redraw(Redraw::Voice);
        match outcome {
            Typed::Nothing | Typed::Moved => Some(Shortcut::VoiceNoop),
            other => {
                self.voice.page.typed = Some(other);
                Some(Shortcut::SpeechField)
            }
        }
    }

    /// What a key left for after the keyboard's filter.
    pub(crate) fn field_shortcut(&mut self) {
        if let Some(typed) = self.voice.page.typed.take() {
            self.speech_typed(typed);
        }
    }

    /// Reads the clipboard's text on a thread and hands it to `done` in the event loop.
    pub(crate) fn read_clipboard(&mut self, done: impl FnOnce(&mut NovaState, String) + 'static) {
        self.read_clipboard_text(64 << 10, move |state, text| {
            let why = match text {
                Ok(text) => return done(state, text),
                Err(crate::keyboard::paste::NoText::Slow) => format!("Буфер обмена не отдал текст за {} с", crate::keyboard::paste::PASTE_WAIT.as_secs()),
                Err(crate::keyboard::paste::NoText::TooLong) => "В буфере обмена слишком длинный текст".into(),
                Err(crate::keyboard::paste::NoText::Unavailable) => "Буфер обмена пуст или недоступен".into(),
            };
            state.voice.page.note = super::Note::new(why, nova_shell_ui::speech::Tone::Bad);
            state.frame.redraw(Redraw::Voice);
        });
    }
}
