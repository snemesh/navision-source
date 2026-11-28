// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The password dialog: a Wi‑Fi network asks for its password before
//! NovaOS joins it, a hidden one for its name first ([`crate::system::wifi_join`]). Root for agents goes through
//! NovaOS's polkit agent instead (`docs/ROOT.md`), not through this dialog.
//!
//! While it is shown the dialog owns the keyboard. No window has the focus,
//! so a key held as it opened is let go for that window, which stops
//! repeating it; every key goes to the dialog as it is, past the dictation
//! key, the screenshot keys and the macOS translation; only switching
//! consoles and leaving NovaOS work as always.

use crate::{
    input::{fixed_shortcut, Shortcut},
    chrome::press::KeyButton,
    state::NovaState,
};
use crate::frame::clock::Redraw;
use smithay::input::keyboard::{Keysym, ModifiersState};
use std::collections::VecDeque;

/// Characters a password may have.
const MAX_LEN: usize = 1024;

/// Linux evdev codes of the keys the dialog answers.
mod key {
    pub const ESC: u32 = 1;
    pub const BACKSPACE: u32 = 14;
    pub const TAB: u32 = 15;
    pub const ENTER: u32 = 28;
    pub const KPENTER: u32 = 96;
}

/// Who asks for a password.
#[derive(Debug, Clone, PartialEq)]
pub enum Asker {
    /// Wi‑Fi network `ssid`; `wrong`: it did not take the last password.
    Network { ssid: String, wrong: bool },
    /// A hidden Wi‑Fi network: its `name` typed first (`on_name`: the keys
    /// go there), then its password; `wrong`: the last join failed.
    Hidden { name: String, on_name: bool, wrong: bool },
}

/// What Enter does in the dialog.
#[derive(Debug, PartialEq, Eq)]
enum Enter {
    /// Not yet: a WPA password is never shorter than eight characters.
    Wait,
    /// From the hidden network's name to its password.
    NextField,
    Send,
}

/// A password asked for.
pub struct PasswordAsk {
    pub asker: Asker,
    /// What the user typed so far.
    pub input: String,
}

impl PasswordAsk {
    pub fn of(asker: Asker) -> Self {
        Self { asker, input: String::new() }
    }

    /// Where the keys go: the hidden network's name, or the password.
    fn field(&mut self) -> &mut String {
        match &mut self.asker {
            Asker::Hidden { name, on_name: true, .. } => name,
            _ => &mut self.input,
        }
    }

    /// Tab: between a hidden network's name and its password.
    fn next_field(&mut self) {
        if let Asker::Hidden { on_name, .. } = &mut self.asker {
            *on_name = !*on_name;
        }
    }

    fn enter(&self) -> Enter {
        let typed = self.input.chars().count();
        let short = (1..crate::system::wifi_join::MIN_PASSWORD).contains(&typed);
        match &self.asker {
            Asker::Network { .. } if typed < crate::system::wifi_join::MIN_PASSWORD => Enter::Wait,
            Asker::Hidden { name, on_name: true, .. } => if name.trim().is_empty() { Enter::Wait } else { Enter::NextField },
            // An open hidden network has no password at all.
            Asker::Hidden { name, .. } if short || name.trim().is_empty() => Enter::Wait,
            Asker::Network { .. } | Asker::Hidden { .. } => Enter::Send,
        }
    }

    /// What the shell draws of it, the dots counted: the server's frame
    /// and the model of a client that draws it itself take the same.
    pub fn view(&self) -> nova_shell_ui::PasswordView<'_> {
        nova_shell_ui::PasswordView { kind: self.kind(), typed: self.input.chars().count() }
    }

    /// What the shell draws of it.
    pub fn kind(&self) -> nova_shell_ui::PasswordFor<'_> {
        match &self.asker {
            Asker::Network { ssid, wrong } => nova_shell_ui::PasswordFor::Network { ssid, wrong: *wrong },
            Asker::Hidden { name, on_name, wrong } => nova_shell_ui::PasswordFor::Hidden { name, on_name: *on_name, wrong: *wrong },
        }
    }
}

/// The requests, the one shown first.
#[derive(Default)]
pub struct Passwords(VecDeque<PasswordAsk>);

impl Passwords {
    pub fn shown(&self) -> Option<&PasswordAsk> {
        self.0.front()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn push(&mut self, ask: PasswordAsk) {
        self.0.push_back(ask);
    }

    /// Network `ssid` waits for its password.
    pub fn asks_for_network(&self, ssid: &str) -> bool {
        self.0.iter().any(|a| matches!(&a.asker, Asker::Network { ssid: s, .. } if s == ssid))
    }

    /// A hidden network's dialog is open or waits.
    pub fn asks_for_hidden(&self) -> bool {
        self.0.iter().any(|a| matches!(a.asker, Asker::Hidden { .. }))
    }

    /// The shown request, which the user types into.
    fn typing(&mut self) -> Option<&mut PasswordAsk> {
        self.0.front_mut()
    }

    /// The shown request ends.
    fn close(&mut self) -> Option<PasswordAsk> {
        self.0.pop_front()
    }
}

/// Do not keep a typed password around.
fn forget(typed: &mut String) {
    typed.clear();
    typed.shrink_to_fit();
}

/// What a pressed key does in the dialog.
#[derive(Debug, PartialEq)]
pub enum DialogKey {
    Submit,
    Cancel,
    Erase,
    /// Tab: the next field.
    Next,
    Type(char),
    Nothing,
}

/// The meaning of pressed key `evdev`; `chord`: Ctrl or ⊞ is held; `ch`:
/// the character it types.
pub fn dialog_key(evdev: u32, chord: bool, ch: Option<char>) -> DialogKey {
    match evdev {
        key::ESC => DialogKey::Cancel,
        key::ENTER | key::KPENTER => DialogKey::Submit,
        key::BACKSPACE => DialogKey::Erase,
        key::TAB if !chord => DialogKey::Next,
        _ if chord => DialogKey::Nothing,
        _ => ch.filter(|c| !c.is_control()).map_or(DialogKey::Nothing, DialogKey::Type),
    }
}

impl NovaState {
    pub fn password_shown(&self) -> bool {
        !self.passwords.is_empty()
    }

    /// Ask the user for a password: shown now, or after the one shown.
    pub fn ask_password(&mut self, ask: PasswordAsk) {
        let first = self.passwords.is_empty();
        self.passwords.push(ask);
        self.frame.redraw(Redraw::Lock);
        if first {
            // The window loses the keyboard: a key held now stops repeating there.
            self.refresh_keyboard_focus();
        }
    }

    /// The dialog's part of the key filter: the shortcut to intercept.
    pub fn password_key(&mut self, pressed: bool, mods: &ModifiersState, evdev: u32, sym: Keysym) -> Shortcut {
        if !pressed {
            return Shortcut::PasswordNoop;
        }
        if let Some(s) = fixed_shortcut(mods, evdev, sym) {
            return s;
        }
        let edit = |state: &mut Self, f: &dyn Fn(&mut String)| {
            if let Some(ask) = state.passwords.typing() {
                f(ask.field());
                state.frame.redraw(Redraw::Lock);
            }
            Shortcut::PasswordNoop
        };
        // Enter and Esc press the dialog's buttons; they act when the key goes up.
        match dialog_key(evdev, mods.ctrl || mods.logo, sym.key_char()) {
            DialogKey::Cancel => Shortcut::ButtonDown(KeyButton::PasswordCancel, evdev),
            DialogKey::Submit => Shortcut::ButtonDown(KeyButton::PasswordSubmit, evdev),
            DialogKey::Next => {
                if let Some(ask) = self.passwords.typing() {
                    ask.next_field();
                    self.frame.redraw(Redraw::Lock);
                }
                Shortcut::PasswordNoop
            }
            DialogKey::Erase => edit(self, &|input| {
                input.pop();
            }),
            DialogKey::Type(c) => edit(self, &|input| {
                if input.chars().count() < MAX_LEN {
                    input.push(c);
                }
            }),
            DialogKey::Nothing => Shortcut::PasswordNoop,
        }
    }

    /// The user allows: the typed password goes to whoever asked.
    pub fn submit_password(&mut self) {
        match self.passwords.shown().map(PasswordAsk::enter) {
            Some(Enter::Wait) => return,
            Some(Enter::NextField) => {
                if let Some(ask) = self.passwords.typing() {
                    ask.next_field();
                }
                self.frame.redraw(Redraw::Lock);
                return;
            }
            _ => {}
        }
        let typed = self.passwords.typing().map(|a| std::mem::take(&mut a.input));
        self.answer_password(typed);
    }

    /// The shown dialog ends: with the password, or `None` (cancel, close).
    pub fn answer_password(&mut self, password: Option<String>) {
        let Some(mut ask) = self.passwords.close() else { return };
        match &ask.asker {
            Asker::Network { ssid, .. } => {
                let ssid = ssid.clone();
                self.network_password(ssid, password, false);
            }
            Asker::Hidden { name, .. } => {
                let name = name.trim().to_owned();
                self.network_password(name, password, true);
            }
        }
        forget(&mut ask.input);
        self.frame.redraw(Redraw::Lock);
        if self.passwords.is_empty() {
            self.refresh_keyboard_focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(ssid: &str) -> PasswordAsk {
        PasswordAsk::of(Asker::Network { ssid: ssid.into(), wrong: false })
    }

    #[test]
    fn networks_wait_their_turn() {
        let mut q = Passwords::default();
        q.push(network("Дом"));
        q.push(network("Офис"));
        assert!(q.asks_for_network("Дом") && q.asks_for_network("Офис") && !q.asks_for_network("Кафе"));
        q.typing().unwrap().input.push_str("hunter22");
        assert!(matches!(q.shown().unwrap().kind(), nova_shell_ui::PasswordFor::Network { ssid: "Дом", wrong: false }));
        assert_eq!(q.close().unwrap().input, "hunter22");
        assert!(!q.asks_for_network("Дом"));
        assert!(q.close().is_some() && q.is_empty());
    }

    #[test]
    fn a_hidden_network_takes_its_name_then_its_password() {
        let mut ask = PasswordAsk::of(Asker::Hidden { name: String::new(), on_name: true, wrong: false });
        assert_eq!(ask.enter(), Enter::Wait, "no name yet");
        ask.field().push_str("Скрытая");
        assert_eq!(ask.enter(), Enter::NextField);
        ask.next_field();
        ask.field().push_str("1234");
        assert_eq!((ask.input.as_str(), ask.enter()), ("1234", Enter::Wait), "the keys went to the password; too short");
        ask.field().push_str("5678");
        assert_eq!(ask.enter(), Enter::Send);
        ask.input.clear();
        assert_eq!(ask.enter(), Enter::Send, "an open hidden network has no password");
        assert_eq!(dialog_key(key::TAB, false, Some('\t')), DialogKey::Next);
        let mut net = network("Дом");
        net.field().push_str("1234567");
        assert_eq!(net.enter(), Enter::Wait);
        net.next_field();
        net.field().push('8');
        assert_eq!(net.enter(), Enter::Send, "Tab changes nothing for one field");
    }

    #[test]
    fn keys_of_the_dialog() {
        assert_eq!(dialog_key(key::ESC, false, None), DialogKey::Cancel);
        assert_eq!(dialog_key(key::KPENTER, false, Some('\r')), DialogKey::Submit);
        assert_eq!(dialog_key(key::BACKSPACE, true, None), DialogKey::Erase);
        assert_eq!(dialog_key(30, false, Some('a')), DialogKey::Type('a'));
        assert_eq!(dialog_key(30, true, Some('a')), DialogKey::Nothing, "Ctrl+A types nothing");
        assert_eq!(dialog_key(15, true, Some('\t')), DialogKey::Nothing, "nor Ctrl+Tab");
    }

    #[test]
    fn t43_the_dots_are_the_characters_typed() {
        let mut net = network("Дом");
        net.field().push_str("пароль1");
        assert_eq!(net.view().typed, 7, "characters, not bytes");
        assert!(matches!(net.view().kind, nova_shell_ui::PasswordFor::Network { ssid: "Дом", wrong: false }));
        let mut hidden = PasswordAsk::of(Asker::Hidden { name: String::new(), on_name: true, wrong: false });
        hidden.field().push_str("Скрытая");
        hidden.next_field();
        hidden.field().push_str("abc");
        assert_eq!(hidden.view().typed, 3, "the dots are the password's, not the name's");
    }
}
