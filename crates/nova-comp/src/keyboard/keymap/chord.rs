// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One key combination as `settings.json` writes it ([`Chord`]): the keys
//! a chord can name, parsing, matching and the captions of its keycaps.

use super::*;

/// Linux evdev codes used here.
pub(super) mod ev {
    pub const ESC: u32 = 1;
    pub const PRINT: u32 = 99;
    pub const N1: u32 = 2;
    pub const N0: u32 = 11;
    pub const BACKSPACE: u32 = 14;
    pub const F1: u32 = 59;
    pub const F10: u32 = 68;
    pub const F11: u32 = 87;
    pub const F12: u32 = 88;
}

/// Keys a chord can name: evdev code, name in `settings.json`, other
/// spellings accepted, caption on a keycap.
pub(super) const KEYS: &[(u32, &str, &[&str], &str)] = &[
    (ev::ESC, "Esc", &["Escape"], "Esc"),
    (12, "-", &["Minus"], "-"),
    (13, "=", &["Equal"], "="),
    (ev::BACKSPACE, "Backspace", &["⌫"], "⌫"),
    (15, "Tab", &[], "Tab"),
    (26, "[", &["BracketLeft"], "["),
    (27, "]", &["BracketRight"], "]"),
    (28, "Enter", &["Return"], "Enter"),
    (39, ";", &["Semicolon"], ";"),
    (40, "'", &["Apostrophe"], "'"),
    (41, "`", &["Grave"], "`"),
    (43, "\\", &["Backslash"], "\\"),
    (51, ",", &["Comma"], ","),
    (52, ".", &["Period"], "."),
    (53, "/", &["Slash"], "/"),
    (57, "Space", &["Пробел"], "Пробел"),
    (ev::PRINT, "Print", &["PrintScreen"], "Print"),
    (102, "Home", &[], "Home"),
    (103, "Up", &["↑"], "↑"),
    (104, "PageUp", &[], "PageUp"),
    (105, "Left", &["←"], "←"),
    (106, "Right", &["→"], "→"),
    (107, "End", &[], "End"),
    (108, "Down", &["↓"], "↓"),
    (109, "PageDown", &[], "PageDown"),
    (110, "Insert", &[], "Insert"),
    (111, "Delete", &["Del"], "Delete"),
];

/// Letters in evdev order of the US layout rows.
pub(super) const LETTERS: [(char, u32); 26] = [
    ('Q', 16), ('W', 17), ('E', 18), ('R', 19), ('T', 20), ('Y', 21), ('U', 22), ('I', 23), ('O', 24), ('P', 25),
    ('A', 30), ('S', 31), ('D', 32), ('F', 33), ('G', 34), ('H', 35), ('J', 36), ('K', 37), ('L', 38),
    ('Z', 44), ('X', 45), ('C', 46), ('V', 47), ('B', 48), ('N', 49), ('M', 50),
];

/// Evdev code of a key name, case-insensitive.
pub(super) fn key_code(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        let up = ch.to_ascii_uppercase();
        if let Some((_, code)) = LETTERS.iter().find(|(l, _)| *l == up) {
            return Some(*code);
        }
        if let Some(d) = ch.to_digit(10) {
            return Some(if d == 0 { ev::N0 } else { ev::N1 + d - 1 });
        }
    }
    if let Some(n) = name.strip_prefix(['F', 'f']).and_then(|n| n.parse::<u32>().ok()) {
        return match n {
            1..=10 => Some(ev::F1 + n - 1),
            11 => Some(ev::F11),
            12 => Some(ev::F12),
            _ => None,
        };
    }
    KEYS.iter()
        .find(|(_, canon, aliases, _)| canon.eq_ignore_ascii_case(name) || aliases.iter().any(|a| a.eq_ignore_ascii_case(name)))
        .map(|(code, ..)| *code)
}

/// `(name, caption)` of a key code.
pub(super) fn key_names(code: u32) -> (String, String) {
    if let Some((l, _)) = LETTERS.iter().find(|(_, c)| *c == code) {
        return (l.to_string(), l.to_string());
    }
    let named = |s: String| (s.clone(), s);
    match code {
        ev::N1..=ev::N0 => named(((code - ev::N1 + 1) % 10).to_string()),
        ev::F1..=ev::F10 => named(format!("F{}", code - ev::F1 + 1)),
        ev::F11 => named("F11".into()),
        ev::F12 => named("F12".into()),
        _ => KEYS
            .iter()
            .find(|(c, ..)| *c == code)
            .map(|(_, canon, _, cap)| (canon.to_string(), cap.to_string()))
            .unwrap_or_else(|| named(format!("#{code}"))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Code(u32),
    /// `#`: the digit keys 1…N.
    Digits,
}

/// One key combination as written in `settings.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub(super) mods: Mods,
    pub(super) key: Key,
    /// Only while a terminal has focus.
    pub(super) terminal: bool,
}

/// Parse `Ctrl+Alt+T`, `Cmd+W @terminal`, `Alt+Shift+#`.
pub fn parse_chord(text: &str) -> Result<Chord, String> {
    let trimmed = text.trim();
    let (body, terminal) = match trimmed.strip_suffix("@terminal") {
        Some(rest) => (rest.trim_end(), true),
        None => (trimmed, false),
    };
    let mut mods = Mods::NONE;
    let mut key = None;
    for part in body.split('+').map(str::trim) {
        if part.is_empty() {
            return Err(format!("«{text}»: an empty key"));
        }
        if key.is_some() {
            return Err(format!("«{text}»: the key must come last"));
        }
        let m = match part.to_lowercase().as_str() {
            "ctrl" | "control" | "⌃" => Mods::CTRL,
            "alt" | "option" | "opt" | "⌥" => Mods::ALT,
            "shift" | "⇧" => Mods::SHIFT,
            "super" | "win" | "logo" | "meta" | "cmd" | "command" | "⌘" => Mods::SUPER,
            _ => {
                key = Some(if part == "#" {
                    Key::Digits
                } else {
                    Key::Code(key_code(part).ok_or_else(|| format!("«{text}»: unknown key «{part}»"))?)
                });
                continue;
            }
        };
        mods = mods.with(m);
    }
    let key = key.ok_or_else(|| format!("«{text}»: no key, only modifiers"))?;
    if mods.without(Mods::SHIFT) == Mods::NONE && key != Key::Code(ev::PRINT) {
        // A bare key or Shift+key would take typing away from apps; Print types nothing.
        return Err(format!("«{text}»: needs Ctrl, Alt or Super"));
    }
    let chord = Chord { mods, key, terminal };
    if let Key::Code(code) = key {
        if reserved(code, mods) {
            return Err(format!("«{text}» is fixed: consoles and leaving NovaOS"));
        }
    }
    Ok(chord)
}

/// Ctrl+Alt+⌫ and Ctrl+Alt+F1…F12 belong to [`crate::input::fixed_shortcut`].
pub(super) fn reserved(code: u32, held: Mods) -> bool {
    held.has(Mods::CTRL.with(Mods::ALT)) && matches!(code, ev::BACKSPACE | ev::F1..=ev::F10 | ev::F11 | ev::F12)
}

impl Chord {
    /// The physical keys it stands for with `desks` desktops: (code, desktop index).
    pub(super) fn keys(&self, desks: usize) -> Vec<(u32, usize)> {
        match self.key {
            Key::Code(code) => vec![(code, 0)],
            Key::Digits => (0..desks.min(MAX_DIGIT_DESKS)).map(|i| (ev::N1 + i as u32, i)).collect(),
        }
    }

    /// As `settings.json` spells it.
    pub fn text(&self, table: Table) -> String {
        let mut parts: Vec<String> = self.mod_names(["Ctrl", "Alt", "Shift", table.super_name()]);
        parts.push(match self.key {
            Key::Digits => "#".into(),
            Key::Code(code) => key_names(code).0,
        });
        let text = parts.join("+");
        if self.terminal { format!("{text} @terminal") } else { text }
    }

    /// Keycaps for Settings; macOS mode shows ⌥ and ⌘.
    pub(super) fn caps(&self, mac: bool, desks: &str) -> Vec<String> {
        let names = if mac { ["Ctrl", "⌥", "Shift", "⌘"] } else { ["Ctrl", "Alt", "Shift", "Super"] };
        let mut caps = self.mod_names(names);
        caps.push(match self.key {
            Key::Digits => desks.to_owned(),
            Key::Code(code) => key_names(code).1,
        });
        caps
    }

    pub(super) fn mod_names(&self, names: [&str; 4]) -> Vec<String> {
        [Mods::CTRL, Mods::ALT, Mods::SHIFT, Mods::SUPER]
            .into_iter()
            .zip(names)
            .filter(|(m, _)| self.mods.has(*m))
            .map(|(_, n)| n.to_owned())
            .collect()
    }
}
