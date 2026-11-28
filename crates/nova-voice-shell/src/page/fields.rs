// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The text fields of Settings → Голос on `nova_edit`: the key, the phrase
//! «Прослушать» reads, «Манера речи» and a new voice's name; and those of
//! the Помощник's «Агенты» (a model of the user's own, an ACP agent's name
//! and command) and «Итог чата» (its text), and Bluetooth's «Дополнительно»
//! (the computer's name, an address to pair with), which use the same fields. One of them
//! has the focus at a time; a key press goes to it as macOS and Linux
//! fields take keys (⌘/Ctrl with a letter, ⌥/⌘ with arrows, Shift to
//! select). What the clipboard does is the caller's ([`Typed`]). Free of
//! Wayland: the compositor hands keys in as [`nova_edit::Key`]s.

use nova_edit::{command, Clip, Command, Field, Key, Lines, Mods};
use nova_shell_ui::FieldId;

/// The longest text of each field.
fn limit(id: FieldId) -> usize {
    match id {
        FieldId::SpeechKey => 4096,
        FieldId::SpeechManner => crate::settings::MAX_INSTRUCTIONS,
        FieldId::SpeechPhrase => 400,
        FieldId::CloneName => 128,
        FieldId::DictWord => nova_voice::dictionary::MAX_LEN,
        FieldId::DictHeard => 400,
        FieldId::AcpName => 128,
        FieldId::AcpCommand => 1024,
        // Bytes: the store's 40 letters (`nova_agent::accounts`) of up to four each.
        FieldId::SubName => 160,
        // `nova_agent::summary::MAX` letters, of up to four bytes each:
        // the service cuts the rest.
        FieldId::SummaryPrompt => 16_000,
        // The Bluetooth name a computer may give itself: 248 bytes (HCI's local name).
        FieldId::BtName => 248,
        // An address with its colons, and room for spaces typed around it.
        FieldId::BtAddress => 32,
    }
}

/// Fields of several lines: Enter is a new line, ⌘↩ is done.
fn takes_lines(id: FieldId) -> bool {
    matches!(id, FieldId::SpeechManner | FieldId::SummaryPrompt)
}

/// What a key did to the fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    /// The text of the field changed.
    Edited(FieldId),
    /// The caret or selection moved.
    Moved,
    /// Put this on the clipboard.
    Copy(String),
    /// Read the clipboard into the focused field.
    Paste,
    /// Enter in a field that does not take lines.
    Enter(FieldId),
    /// Esc: the field let go of the focus.
    Left(FieldId),
    Nothing,
}

#[derive(Debug, Default)]
pub struct Fields {
    key: Field,
    phrase: Field,
    manner: Field,
    name: Field,
    word: Field,
    heard: Field,
    acp_name: Field,
    acp_command: Field,
    sub_name: Field,
    summary: Field,
    bt_name: Field,
    bt_address: Field,
    pub focus: Option<FieldId>,
}

impl Fields {
    pub fn get(&self, id: FieldId) -> &Field {
        match id {
            FieldId::SpeechKey => &self.key,
            FieldId::SpeechPhrase => &self.phrase,
            FieldId::SpeechManner => &self.manner,
            FieldId::CloneName => &self.name,
            FieldId::DictWord => &self.word,
            FieldId::DictHeard => &self.heard,
            FieldId::AcpName => &self.acp_name,
            FieldId::AcpCommand => &self.acp_command,
            FieldId::SubName => &self.sub_name,
            FieldId::SummaryPrompt => &self.summary,
            FieldId::BtName => &self.bt_name,
            FieldId::BtAddress => &self.bt_address,
        }
    }

    fn get_mut(&mut self, id: FieldId) -> &mut Field {
        match id {
            FieldId::SpeechKey => &mut self.key,
            FieldId::SpeechPhrase => &mut self.phrase,
            FieldId::SpeechManner => &mut self.manner,
            FieldId::CloneName => &mut self.name,
            FieldId::DictWord => &mut self.word,
            FieldId::DictHeard => &mut self.heard,
            FieldId::AcpName => &mut self.acp_name,
            FieldId::AcpCommand => &mut self.acp_command,
            FieldId::SubName => &mut self.sub_name,
            FieldId::SummaryPrompt => &mut self.summary,
            FieldId::BtName => &mut self.bt_name,
            FieldId::BtAddress => &mut self.bt_address,
        }
    }

    pub fn text(&self, id: FieldId) -> &str {
        self.get(id).text()
    }

    /// Replaces a field's text (the caret at its end, no past).
    pub fn set(&mut self, id: FieldId, text: &str) {
        *self.get_mut(id) = Field::new(text);
    }

    /// Empties a field, leaving no trace of what it held (the key).
    pub fn clear(&mut self, id: FieldId) {
        *self.get_mut(id) = Field::default();
    }

    /// A press on field `id` at byte `at`: it takes the focus there.
    pub fn press(&mut self, id: FieldId, at: usize) {
        self.focus = Some(id);
        let f = self.get_mut(id);
        let mut at = at.min(f.text().len());
        while !f.text().is_char_boundary(at) {
            at -= 1;
        }
        f.place(at, false);
    }

    /// The focused field lets go.
    pub fn blur(&mut self) -> Option<FieldId> {
        self.focus.take()
    }

    /// What the shell draws of field `id`.
    pub fn view(&self, id: FieldId) -> nova_settings::Field {
        let f = self.get(id);
        let (anchor, caret) = match f.selection() {
            Some(r) if f.caret() == r.start => (r.end, r.start),
            Some(r) => (r.start, r.end),
            None => (f.caret(), f.caret()),
        };
        nova_settings::Field { text: f.text().to_owned(), caret, anchor, focused: self.focus == Some(id), masked: id == FieldId::SpeechKey, placeholder: String::new() }
    }

    /// Text pasted into the focused field (one line where lines are not taken).
    pub fn paste(&mut self, text: &str) -> Option<FieldId> {
        let id = self.focus?;
        let mut text = if takes_lines(id) { text.replace("\r\n", "\n") } else { text.split(['\r', '\n']).next().unwrap_or("").to_string() };
        if id == FieldId::SpeechKey {
            text = text.trim().chars().filter(|c| c.is_ascii_graphic()).collect();
        }
        let f = self.get_mut(id);
        let room = limit(id).saturating_sub(f.text().len() - f.selected().map_or(0, str::len));
        let mut end = text.len().min(room);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        f.paste(&text[..end]);
        Some(id)
    }

    /// A key with `typed` text (what the layout gives it) to the focused field.
    pub fn key(&mut self, key: Key, mods: Mods, typed: Option<char>) -> Typed {
        let Some(id) = self.focus else { return Typed::Nothing };
        let lines = takes_lines(id);
        match key {
            Key::Escape => {
                self.focus = None;
                return Typed::Left(id);
            }
            Key::Enter if !lines || mods.cmd => return Typed::Enter(id),
            Key::Enter => return self.insert(id, '\n'),
            _ => {}
        }
        if let Some(cmd) = command(key, mods) {
            let masked = id == FieldId::SpeechKey;
            let f = self.get_mut(id);
            let before = f.revision();
            let layout = Lines::plain(f.text());
            // A key is never copied out of its field.
            if masked && matches!(cmd, Command::Copy | Command::Cut) {
                return Typed::Nothing;
            }
            return match f.apply(&cmd, &layout) {
                // A cut changes the text too: the caller reads the field again.
                Some(Clip::Copy(text)) => Typed::Copy(text),
                Some(Clip::Paste) => Typed::Paste,
                None if f.revision() != before => Typed::Edited(id),
                None => Typed::Moved,
            };
        }
        match typed.filter(|c| !c.is_control()) {
            Some(c) if !mods.cmd => self.insert(id, c),
            _ => Typed::Nothing,
        }
    }

    fn insert(&mut self, id: FieldId, c: char) -> Typed {
        if id == FieldId::SpeechKey && !c.is_ascii_graphic() {
            return Typed::Nothing;
        }
        let f = self.get_mut(id);
        if f.text().len() + c.len_utf8() > limit(id) && f.selection().is_none() {
            return Typed::Nothing;
        }
        f.type_text(c.encode_utf8(&mut [0; 4]));
        Typed::Edited(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { cmd: false, alt: false, shift: false };
    const CMD: Mods = Mods { cmd: true, alt: false, shift: false };

    fn typed(f: &mut Fields, text: &str) {
        for c in text.chars() {
            f.key(Key::Char(c), NONE, Some(c));
        }
    }

    #[test]
    fn a_press_focuses_and_keys_edit_like_a_mac_field() {
        let mut f = Fields::default();
        assert_eq!(f.key(Key::Char('a'), NONE, Some('a')), Typed::Nothing, "nothing focused");
        f.press(FieldId::SpeechPhrase, 0);
        typed(&mut f, "Привет мир");
        assert_eq!(f.text(FieldId::SpeechPhrase), "Привет мир");
        f.key(Key::Left, Mods { alt: true, ..NONE }, None);
        f.key(Key::Backspace, Mods { alt: true, ..NONE }, None);
        assert_eq!(f.text(FieldId::SpeechPhrase), "мир", "⌥⌫ deletes a word");
        assert_eq!(f.key(Key::Char('z'), CMD, Some('z')), Typed::Edited(FieldId::SpeechPhrase), "⌘Z");
        assert_eq!(f.text(FieldId::SpeechPhrase), "Привет мир");
        f.key(Key::Char('a'), CMD, Some('a'));
        assert_eq!(f.key(Key::Char('c'), CMD, Some('c')), Typed::Copy("Привет мир".into()));
        assert_eq!(f.key(Key::Char('v'), CMD, Some('v')), Typed::Paste);
        assert_eq!(f.key(Key::Char('ф'), CMD, Some('ф')), Typed::Moved, "⌘A on a Russian layout");
        assert_eq!(f.key(Key::Enter, NONE, None), Typed::Enter(FieldId::SpeechPhrase));
        assert_eq!(f.key(Key::Escape, NONE, None), Typed::Left(FieldId::SpeechPhrase));
        assert_eq!(f.focus, None);
        f.press(FieldId::SpeechPhrase, 3);
        assert_eq!(f.view(FieldId::SpeechPhrase).caret, 2, "held on a letter's boundary");
    }

    #[test]
    fn the_key_field_takes_only_a_key_and_never_gives_it_away() {
        let mut f = Fields::default();
        f.press(FieldId::SpeechKey, 0);
        typed(&mut f, "sk-1 й");
        assert_eq!(f.text(FieldId::SpeechKey), "sk-1", "no spaces, no letters of other alphabets");
        f.key(Key::Char('a'), CMD, Some('a'));
        assert_eq!(f.key(Key::Char('c'), CMD, Some('c')), Typed::Nothing, "never copied");
        assert_eq!(f.key(Key::Char('x'), CMD, Some('x')), Typed::Nothing);
        assert_eq!(f.paste("  sk-proj-ABC\n"), Some(FieldId::SpeechKey));
        assert_eq!(f.text(FieldId::SpeechKey), "sk-proj-ABC", "the selection replaced, trimmed");
        assert!(f.view(FieldId::SpeechKey).masked);
        f.clear(FieldId::SpeechKey);
        assert_eq!(f.text(FieldId::SpeechKey), "");
    }

    #[test]
    fn the_manner_takes_lines_and_fields_keep_to_their_limits() {
        let mut f = Fields::default();
        f.press(FieldId::SpeechManner, 0);
        typed(&mut f, "Тепло");
        assert_eq!(f.key(Key::Enter, NONE, None), Typed::Edited(FieldId::SpeechManner));
        typed(&mut f, "и тихо");
        assert_eq!(f.text(FieldId::SpeechManner), "Тепло\nи тихо");
        assert_eq!(f.key(Key::Enter, CMD, None), Typed::Enter(FieldId::SpeechManner), "⌘↩ is done");
        f.press(FieldId::CloneName, 0);
        f.paste(&"я".repeat(500));
        assert!(f.text(FieldId::CloneName).len() <= 128);
        f.paste("x\nновая строка");
        assert!(!f.text(FieldId::CloneName).contains('\n'));
        f.press(FieldId::SummaryPrompt, 0);
        f.paste("Кратко.\r\nСписком.");
        assert_eq!(f.key(Key::Enter, NONE, None), Typed::Edited(FieldId::SummaryPrompt));
        assert_eq!(f.text(FieldId::SummaryPrompt), "Кратко.\nСписком.\n", "the summary's text takes lines too");
    }
}
