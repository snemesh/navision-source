// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar's keys. While it is open it has the keyboard, past the
//! dictation key and the layout switcher (in macOS mode ⌘ still reads as
//! Ctrl): ↑ ↓ move the selection, Enter runs it, Esc closes the bar, its
//! own shortcut closes it again, and the rest edit the query as any text
//! field does ([`nova_edit`]: words, selection, undo, the clipboard); Tab
//! goes to the row that asks Nova. While she answers, the keys are the
//! answer's ([`super::ask`]). Other shortcuts wait until it is closed;
//! switching consoles and leaving NovaOS work as always. The control socket
//! presses the same keys.

use crate::frame::clock::Redraw;
use super::*;
use super::ask::AnswerKey;
use crate::input::{fixed_shortcut, Shortcut};
use nova_edit::{Clip, Key, Lines, Mods};
use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    wayland::selection::data_device::set_data_device_selection,
};

/// Characters a query may have.
const MAX_LEN: usize = 256;
/// Bytes of the clipboard read for a paste, at most.
const MAX_PASTE: usize = 4096;

/// Linux evdev codes of the keys the bar answers itself.
mod key {
    pub const ESC: u32 = 1;
    pub const BACKSPACE: u32 = 14;
    pub const TAB: u32 = 15;
    pub const ENTER: u32 = 28;
    pub const KP_ENTER: u32 = 96;
    pub const HOME: u32 = 102;
    pub const UP: u32 = 103;
    pub const LEFT: u32 = 105;
    pub const RIGHT: u32 = 106;
    pub const END: u32 = 107;
    pub const DOWN: u32 = 108;
    pub const DELETE: u32 = 111;
}

/// A key of the bar's own, besides the field's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKey {
    Up,
    Down,
    Enter,
    Escape,
    Tab,
    /// ← →: the buttons of a permission Nova waits for.
    Left,
    Right,
}

/// What a pressed key does in the bar.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Press {
    Bar(CommandKey),
    /// A key of the field, as a text field takes it.
    Field(Key),
    Nothing,
}

/// The meaning of key `evdev` typing `ch`.
fn press(evdev: u32, ch: Option<char>) -> Press {
    Press::Bar(match evdev {
        key::ESC => CommandKey::Escape,
        key::ENTER | key::KP_ENTER => CommandKey::Enter,
        key::UP => CommandKey::Up,
        key::DOWN => CommandKey::Down,
        key::TAB => CommandKey::Tab,
        key::LEFT => return Press::Field(Key::Left),
        key::RIGHT => return Press::Field(Key::Right),
        key::HOME => return Press::Field(Key::Home),
        key::END => return Press::Field(Key::End),
        key::BACKSPACE => return Press::Field(Key::Backspace),
        key::DELETE => return Press::Field(Key::Delete),
        _ => return ch.filter(|c| !c.is_control()).map_or(Press::Nothing, |c| Press::Field(Key::Char(c))),
    })
}

/// Shortcuts that still work while the bar is open: its own, the
/// Помощник's, consoles, leaving NovaOS, the system keys (volume,
/// brightness), a held dialog key.
fn lets_through(s: Shortcut) -> bool {
    matches!(s, Shortcut::CommandBar | Shortcut::CommandBarKey | Shortcut::OpenBrain | Shortcut::Vt(_) | Shortcut::Quit | Shortcut::System(..) | Shortcut::ButtonUp(_))
}

impl NovaState {
    /// The bar's part of the key filter: what to intercept.
    pub fn command_bar_key(&mut self, pressed: bool, mods: &ModifiersState, evdev: u32, sym: Keysym) -> Shortcut {
        if !pressed {
            return Shortcut::CommandBarKey;
        }
        if let Some(s) = fixed_shortcut(mods, evdev, sym) {
            return s;
        }
        // Its own shortcut closes it, the Помощник's opens that.
        if let Some(s @ (Shortcut::CommandBar | Shortcut::OpenBrain)) = crate::input::shortcut(self.input.keymap(), mods, evdev, sym, false) {
            return s;
        }
        let mods = Mods { cmd: mods.ctrl || mods.logo, alt: mods.alt, shift: mods.shift };
        if self.nova_answering() {
            // The question stays as asked: only the answer's keys.
            match press(evdev, sym.key_char()) {
                Press::Bar(k) => self.command_key(k),
                Press::Field(Key::Left) => self.command_key(CommandKey::Left),
                Press::Field(Key::Right) => self.command_key(CommandKey::Right),
                Press::Field(Key::Char(c @ '1'..='9')) => self.answer_key(AnswerKey::Digit(c as usize - '0' as usize)),
                _ => {}
            }
            return Shortcut::CommandBarKey;
        }
        match press(evdev, sym.key_char()) {
            Press::Bar(k) => self.command_key(k),
            Press::Field(k) => self.command_edit(k, mods),
            Press::Nothing => {}
        }
        Shortcut::CommandBarKey
    }

    /// Whether `s` may run now: while the bar is open, only [`lets_through`];
    /// the Помощник's shortcut closes the bar first.
    pub fn command_bar_gate(&mut self, s: Shortcut) -> bool {
        if !self.command_bar_open() {
            return true;
        }
        if s == Shortcut::OpenBrain {
            self.close_command_bar();
        }
        lets_through(s)
    }

    /// One of the bar's own keys.
    pub fn command_key(&mut self, k: CommandKey) {
        if self.nova_answering() {
            let key = match k {
                CommandKey::Enter => AnswerKey::Enter,
                CommandKey::Escape => AnswerKey::Escape,
                CommandKey::Tab => AnswerKey::Switch,
                CommandKey::Left => AnswerKey::Left,
                CommandKey::Right => AnswerKey::Right,
                CommandKey::Up => AnswerKey::Up,
                CommandKey::Down => AnswerKey::Down,
            };
            return self.answer_key(key);
        }
        let Some(open) = self.shell.command_mut().open.as_mut() else { return };
        let last = open.rows.len().saturating_sub(1);
        match k {
            CommandKey::Up => open.selected = open.selected.saturating_sub(1),
            CommandKey::Down => open.selected = (open.selected + 1).min(last),
            CommandKey::Enter => {
                let i = open.selected;
                return self.run_command_row(i);
            }
            CommandKey::Escape => return self.close_command_bar(),
            CommandKey::Tab => open.tab(),
            CommandKey::Left | CommandKey::Right => return,
        }
        self.frame.redraw(Redraw::CommandBar);
    }

    /// A key of the field: typed, or a command of a text field.
    fn command_edit(&mut self, k: Key, mods: Mods) {
        let Some(open) = self.shell.command_mut().open.as_mut() else { return };
        let before = open.field.revision();
        let mut clip = None;
        match nova_edit::command(k, mods) {
            Some(command) => {
                let lines = Lines::plain(open.field.text());
                clip = open.field.apply(&command, &lines);
            }
            None => {
                if let Key::Char(c) = k {
                    if !mods.cmd && open.field.text().chars().count() < MAX_LEN {
                        open.field.type_text(c.encode_utf8(&mut [0; 4]));
                    }
                }
            }
        }
        if open.field.revision() != before {
            open.ask();
        }
        self.frame.redraw(Redraw::CommandBar);
        match clip {
            Some(Clip::Copy(text)) => {
                let clip = crate::handlers::Clip::Text(text);
                set_data_device_selection(&self.dh, &self.seat, clip.mime_types(), std::sync::Arc::new(clip));
            }
            Some(Clip::Paste) => self.command_paste(),
            None => {}
        }
    }

    /// Read the clipboard on a thread; its first line goes into the query.
    fn command_paste(&mut self) {
        // A clipboard owner that gives no text leaves the query as it was.
        self.read_clipboard_text(MAX_PASTE, |state, text| match text {
            Ok(text) => state.command_pasted(&text),
            Err(why) => tracing::debug!(?why, "command bar: no text to paste"),
        });
    }

    fn command_pasted(&mut self, text: &str) {
        let Some(open) = self.shell.command_mut().open.as_mut() else { return };
        let line: String = text.lines().next().unwrap_or("").chars().take(MAX_LEN.saturating_sub(open.field.text().chars().count())).collect();
        if !line.is_empty() {
            open.field.paste(&line);
            open.ask();
            self.frame.redraw(Redraw::CommandBar);
        }
    }

    /// [`nova_ipc::Request::CommandBar`]: opens or closes it, types into it,
    /// presses one of its keys; then what it shows.
    pub(crate) fn ipc_command_bar(&mut self, open: Option<bool>, text: Option<String>, key: Option<nova_ipc::CommandKey>) -> nova_ipc::Message {
        match open {
            Some(true) => self.open_command_bar(),
            Some(false) => self.close_command_bar(),
            None => {}
        }
        if let (Some(text), Some(open)) = (text, self.shell.command_mut().open.as_mut()) {
            open.field = nova_edit::Field::new(&text.chars().take(MAX_LEN).collect::<String>());
            open.ask();
            self.frame.redraw(Redraw::CommandBar);
        }
        if let Some(k) = key {
            self.command_key(match k {
                nova_ipc::CommandKey::Up => CommandKey::Up,
                nova_ipc::CommandKey::Down => CommandKey::Down,
                nova_ipc::CommandKey::Enter => CommandKey::Enter,
                nova_ipc::CommandKey::Escape => CommandKey::Escape,
                nova_ipc::CommandKey::Tab => CommandKey::Tab,
                nova_ipc::CommandKey::Left => CommandKey::Left,
                nova_ipc::CommandKey::Right => CommandKey::Right,
            });
        }
        let open = self.shell.command().open.as_ref();
        nova_ipc::Message::CommandBar {
            open: open.is_some(),
            text: open.map(|o| o.field.text().to_owned()).unwrap_or_default(),
            rows: open.map(|o| o.rows.iter().map(|r| nova_ipc::CommandRowInfo { title: r.title.clone(), tag: r.tag.clone() }).collect()).unwrap_or_default(),
            selected: open.map_or(0, |o| o.selected),
            answer: open.and_then(|o| o.asked.as_ref()).map(super::ask::Asked::info),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_the_bar_and_of_its_field() {
        assert_eq!(press(key::ESC, None), Press::Bar(CommandKey::Escape));
        assert_eq!(press(key::KP_ENTER, Some('\r')), Press::Bar(CommandKey::Enter));
        assert_eq!(press(key::DOWN, None), Press::Bar(CommandKey::Down));
        assert_eq!(press(key::TAB, Some('\t')), Press::Bar(CommandKey::Tab));
        assert_eq!(press(key::BACKSPACE, Some('\u{8}')), Press::Field(Key::Backspace));
        assert_eq!(press(20, Some('е')), Press::Field(Key::Char('е')), "letters type in the layout on");
        assert_eq!(press(29, None), Press::Nothing, "a modifier alone");
    }

    #[test]
    fn other_shortcuts_wait_while_it_is_open() {
        assert!(lets_through(Shortcut::CommandBar) && lets_through(Shortcut::Vt(3)) && lets_through(Shortcut::Quit));
        assert!(!lets_through(Shortcut::Close) && !lets_through(Shortcut::FocusNext) && !lets_through(Shortcut::ToggleControl));
    }
}
