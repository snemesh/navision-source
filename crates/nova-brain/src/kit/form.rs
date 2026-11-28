// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The one-line fields of «Настроить»: a search on each tab, the addresses
//! and names of what is added, and the name typed to confirm a dangerous
//! install. One has the keyboard at a time; what is typed in each stays
//! until the page closes.

use crate::{Draft, Effect, Key, Mods};

/// A field of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// The search of the tab shown (installed and the catalogs).
    Search,
    /// «Добавить маркетплейс»: its address (owner/repo, git or https URL, path).
    Market,
    /// «Установить навык»: a folder, an archive or a git address.
    SkillSource,
    /// «Новый навык»: its name.
    SkillName,
    /// «Добавить сервер»: its name.
    ServerName,
    /// «Добавить сервер»: its command line (stdio) or address (http, sse).
    ServerHow,
    /// «Добавить сервер»: its environment or headers, `KEY=value` apart by spaces.
    ServerEnv,
    /// The name of a dangerous package, typed to install it anyway.
    Confirm,
    /// Connecting Telegram ([`super::connect`]): the app key's two halves,
    /// the phone number, the login code and the cloud password.
    TgApiId,
    TgApiHash,
    TgPhone,
    TgCode,
    TgPassword,
}

impl Field {
    /// A secret: drawn as dots, and emptied once handed on. Telegram's login
    /// code is one: with it (and no cloud password) the account is signed into.
    pub fn secret(self) -> bool {
        matches!(self, Field::TgApiHash | Field::TgCode | Field::TgPassword)
    }
}

/// The fields' texts and which has the keyboard.
#[derive(Debug, Default)]
pub struct Fields {
    drafts: Vec<(Field, Draft)>,
    focus: Option<Field>,
}

impl Fields {
    /// What is typed in `field`.
    pub fn text(&self, field: Field) -> &str {
        self.drafts.iter().find(|(f, _)| *f == field).map_or("", |(_, d)| d.text())
    }

    /// `field`'s draft, made empty when first wanted.
    pub fn draft(&mut self, field: Field) -> &mut Draft {
        if let Some(i) = self.drafts.iter().position(|(f, _)| *f == field) {
            return &mut self.drafts[i].1;
        }
        self.drafts.push((field, Draft::default()));
        &mut self.drafts.last_mut().expect("just pushed").1
    }

    /// `field`'s draft as drawn: none when nothing was typed in it yet.
    pub fn shown(&self, field: Field) -> Option<&Draft> {
        self.drafts.iter().find(|(f, _)| *f == field).map(|(_, d)| d)
    }

    pub fn focus(&self) -> Option<Field> {
        self.focus
    }

    /// Give `field` the keyboard (`None`: no field has it).
    pub fn focus_on(&mut self, field: Option<Field>) {
        self.focus = field;
    }

    /// What is typed in `field`, taken out of it (a secret is not kept once sent).
    pub fn take(&mut self, field: Field) -> String {
        let text = self.text(field).to_string();
        self.clear(field);
        text
    }

    /// Empty `field`.
    pub fn clear(&mut self, field: Field) {
        self.drafts.retain(|(f, _)| *f != field);
    }

    /// A key for the field with the keyboard; `None` when none has it.
    pub fn key(&mut self, key: Key, mods: Mods) -> Option<Option<Effect>> {
        let field = self.focus?;
        let draft = self.draft(field);
        Some(match key {
            Key::Char(c) if !mods.cmd => {
                draft.type_text(c.encode_utf8(&mut [0; 4]));
                None
            }
            // A secret is drawn as dots and never copied out (as a model server's key).
            _ if field.secret() && matches!(nova_edit::command(key, mods), Some(nova_edit::Command::Copy | nova_edit::Command::Cut)) => None,
            _ => crate::rename::edit(draft, key, mods),
        })
    }

    /// Pasted text for the field with the keyboard, on one line; false when none has it.
    pub fn paste(&mut self, text: &str) -> bool {
        let Some(field) = self.focus else { return false };
        self.draft(field).paste(&text.replace(['\n', '\r', '\t'], " "));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_goes_to_the_field_with_the_keyboard() {
        let mut f = Fields::default();
        assert!(f.key(Key::Char('a'), Mods::default()).is_none(), "no field: not taken");
        f.focus_on(Some(Field::Market));
        f.key(Key::Char('o'), Mods::default());
        assert!(f.paste("wner/\nrepo"));
        assert_eq!(f.text(Field::Market), "owner/ repo");
        assert_eq!(f.text(Field::Search), "");
        f.clear(Field::Market);
        assert_eq!(f.text(Field::Market), "");
    }

    #[test]
    fn a_secret_field_is_neither_copied_nor_cut() {
        // ⌘A ⌘C once put Telegram's password on the clipboard (#2270).
        let cmd = Mods { cmd: true, ..Mods::default() };
        let mut f = Fields::default();
        f.focus_on(Some(Field::TgPassword));
        for c in "hunter2".chars() {
            f.key(Key::Char(c), Mods::default());
        }
        f.key(Key::Char('a'), cmd);
        assert!(!matches!(f.key(Key::Char('c'), cmd), Some(Some(Effect::Copy(_)))), "copied");
        assert!(!matches!(f.key(Key::Char('x'), cmd), Some(Some(Effect::Copy(_)))), "cut");
        assert_eq!(f.text(Field::TgPassword), "hunter2", "the secret stays typed");
        f.focus_on(Some(Field::TgPhone));
        f.paste("+100");
        f.key(Key::Char('a'), cmd);
        assert!(matches!(f.key(Key::Char('c'), cmd), Some(Some(Effect::Copy(_)))), "a plain field still copies");
    }

    /// The login code Telegram sends signs in like a password: dots on the
    /// screen and to a screen reader, never kept once sent (#1593).
    #[test]
    fn telegram_s_secrets_are_secret() {
        for f in [Field::TgApiHash, Field::TgCode, Field::TgPassword] {
            assert!(f.secret(), "{f:?}");
        }
        for f in [Field::Search, Field::TgApiId, Field::TgPhone] {
            assert!(!f.secret(), "{f:?}");
        }
    }
}
