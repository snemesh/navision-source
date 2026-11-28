// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the dialog says, in Russian: gnome-keyring speaks the language of
//! its own environment (English on a machine whose systemd user manager has
//! `LANG=en_US`), so the sentences it sends are matched against its own
//! templates (`pkcs11/wrap-layer/gkm-wrap-prompt.c`, `daemon/dbus/`) and
//! said our way. A sentence we do not know is shown as it came.

use super::Props;

/// The dialog's words for one prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub heading: String,
    pub subtitle: String,
    pub allow: String,
    /// The daemon's reason the last password did not do, if any.
    pub warning: Option<String>,
}

/// The name between “ and ” in `text` after `prefix`, if `text` is that template.
fn quoted<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(prefix)?;
    let rest = rest.strip_prefix('“')?;
    rest.split_once('”').map(|(name, _)| name)
}

/// gnome-keyring escapes the keyring's name as markup in some sentences.
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

fn description(d: &str) -> String {
    let d = d.trim();
    if d.starts_with("The password you use to log in to your computer no longer matches") {
        return "Пароль входа больше не совпадает с паролем связки «login». Введите её прежний пароль: дальше она будет открываться паролем входа.".into();
    }
    if d.starts_with("The login keyring did not get unlocked") {
        return "Связка «login» не открылась при входе в систему.".into();
    }
    if let Some(name) = quoted(d, "An application wants access to the keyring ") {
        return format!("Программа просит связку ключей «{}», а она заперта.", unescape(name));
    }
    if let Some(name) = quoted(d, "An application wants to create a new keyring called ") {
        return format!("Программа заводит новую связку ключей «{}». Придумайте для неё пароль.", unescape(name));
    }
    if let Some(name) = quoted(d, "An application wants access to ") {
        return format!("Программа просит «{}», а это заперто.", unescape(name));
    }
    if let Some(name) = quoted(d, "To change the password for ") {
        return format!("Чтобы сменить пароль «{}», нужен прежний пароль.", unescape(name));
    }
    if let Some(name) = quoted(d, "Type a new password for ") {
        return format!("Новый пароль для «{}».", unescape(name));
    }
    unescape(d)
}

fn warning(w: &str) -> String {
    match w.trim() {
        "The unlock password was incorrect" | "The original password was incorrect" => "Неверный пароль".into(),
        "Passwords do not match." => "Пароли не совпадают".into(),
        other => other.to_string(),
    }
}

/// The words for `props`.
pub fn say(props: &Props) -> Said {
    let heading = if props.password_new {
        "Новый пароль связки ключей"
    } else if props.title.contains("Change") {
        "Смена пароля связки ключей"
    } else {
        "Отоприте связку ключей"
    };
    let source = if props.description.trim().is_empty() { &props.message } else { &props.description };
    Said {
        heading: heading.into(),
        subtitle: description(source),
        allow: if props.password_new { "Сохранить".into() } else { "Отпереть".into() },
        warning: Some(props.warning.trim()).filter(|w| !w.is_empty()).map(warning),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(title: &str, description: &str) -> Props {
        Props { title: title.into(), description: description.into(), ..Props::default() }
    }

    #[test]
    fn the_daemons_sentences_are_said_in_russian() {
        let s = say(&props("Unlock Keyring", "An application wants access to the keyring “Login”, but it is locked"));
        assert_eq!(s.heading, "Отоприте связку ключей");
        assert_eq!(s.subtitle, "Программа просит связку ключей «Login», а она заперта.");
        assert_eq!(s.allow, "Отпереть");
        let s = say(&props("Unlock Login Keyring", "The login keyring did not get unlocked when you logged into your computer."));
        assert_eq!(s.subtitle, "Связка «login» не открылась при входе в систему.");
        let s = say(&props("Unlock Keyring", "An application wants access to the keyring “a &amp; b”, but it is locked"));
        assert!(s.subtitle.contains("«a & b»"), "{}", s.subtitle);
    }

    #[test]
    fn a_new_keyring_is_a_new_password() {
        let p = Props { password_new: true, ..props("New Keyring Password", "An application wants to create a new keyring called “Work”. Choose the password you want to use for it.") };
        let s = say(&p);
        assert_eq!((s.heading.as_str(), s.allow.as_str()), ("Новый пароль связки ключей", "Сохранить"));
        assert!(s.subtitle.contains("«Work»"));
    }

    #[test]
    fn warnings_and_strangers() {
        let p = Props { warning: "The unlock password was incorrect".into(), ..props("x", "Что-то своё") };
        let s = say(&p);
        assert_eq!(s.warning.as_deref(), Some("Неверный пароль"));
        assert_eq!(s.subtitle, "Что-то своё");
        assert_eq!(say(&props("x", "")).warning, None);
    }
}
