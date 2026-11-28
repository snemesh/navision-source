// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Shortcuts as the keyboard in use names them. NovaOS writes them the
//! macOS way («⇧⌘Z», «⌘K»); on a PC keyboard ⌘'s work is Ctrl's, so they
//! read «Ctrl+Shift+Z», «Ctrl+K» there, and a ⌘ named alone (a key, not a
//! shortcut: «правый ⌘») is the Win key.

use std::borrow::Cow;

const MODS: [char; 4] = ['⌃', '⌥', '⇧', '⌘'];

/// `text` with every shortcut in it as a `mac` keyboard or a PC one names it.
pub fn caption(text: &str, mac: bool) -> Cow<'_, str> {
    if mac || !text.contains(MODS) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if !MODS.contains(&c) {
            out.push(c);
            continue;
        }
        let mut run = vec![c];
        while let Some(&m) = chars.peek().filter(|m| MODS.contains(m)) {
            run.push(m);
            chars.next();
        }
        let has = |m: char| run.contains(&m);
        // A key follows: a shortcut, ⌘ doing Ctrl's work.
        let shortcut = chars.peek().is_some_and(|k| !k.is_whitespace() && !matches!(k, ',' | '.' | ';' | ':' | ')' | '»'));
        let names: Vec<&str> = [
            (has('⌃') || (shortcut && has('⌘')), "Ctrl"),
            (has('⌥'), "Alt"),
            (has('⇧'), "Shift"),
            (!shortcut && has('⌘'), "Win"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        out.push_str(&names.join("+"));
        if shortcut {
            out.push('+');
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::caption;

    #[test]
    fn a_pc_keyboard_reads_command_as_ctrl() {
        assert_eq!(caption("⌘K", false), "Ctrl+K");
        assert_eq!(caption("⇧⌘Z", false), "Ctrl+Shift+Z");
        assert_eq!(caption("⌘⇧R", false), "Ctrl+Shift+R");
        assert_eq!(caption("⌃⌥⌘F", false), "Ctrl+Alt+F");
    }

    #[test]
    fn shortcuts_inside_a_sentence() {
        assert_eq!(caption("Отменить · ⌘Z", false), "Отменить · Ctrl+Z");
        assert_eq!(caption("⌘N — новый файл, ⌘O — открыть", false), "Ctrl+N — новый файл, Ctrl+O — открыть");
        assert_eq!(caption("Копировать снимок · ⌘C, текст с него · ⇧⌘C", false), "Копировать снимок · Ctrl+C, текст с него · Ctrl+Shift+C");
        assert_eq!(caption("в открытом окне — ⌘+ и ⌘−", false), "в открытом окне — Ctrl++ и Ctrl+−");
        assert_eq!(caption("без «Bearer» (⌘V)", false), "без «Bearer» (Ctrl+V)");
    }

    #[test]
    fn a_command_key_named_alone_is_win() {
        assert_eq!(caption("Слушаю · правый ⌘ — завершить", false), "Слушаю · правый Win — завершить");
        assert_eq!(caption("Правый ⌘", false), "Правый Win");
    }

    #[test]
    fn a_mac_keyboard_and_plain_text_stay_as_they_are() {
        assert_eq!(caption("⇧⌘Z", true), "⇧⌘Z");
        assert!(matches!(caption("Сохранить · Enter", false), std::borrow::Cow::Borrowed(_)));
    }
}
