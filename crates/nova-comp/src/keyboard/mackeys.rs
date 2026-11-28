// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! macOS keyboard behaviour for Apple keyboards.
//!
//! On macOS, ⌘ does what Ctrl does on Linux (⌘C copies, ⌘Tab switches apps)
//! while Ctrl keeps its terminal meaning (Ctrl+C interrupts). Linux apps only
//! know Ctrl, so in macOS mode the physical ⌘ key never reaches clients: a key
//! pressed with ⌘ held is either a shell shortcut (the macOS table of
//! [`crate::keyboard::keymap`]), or re-sent with the modifiers the focused app expects:
//!
//! * regular apps: ⌘X → Ctrl+X;
//! * terminals: ⌘X → Ctrl+Shift+X (foot copies on Ctrl+Shift+C), zoom keys
//!   stay Ctrl+= / Ctrl+- / Ctrl+0; so does a terminal drawn inside
//!   NovaOS's own app while it has the keys (text-input purpose `terminal`);
//! * text navigation: ⌘← / ⌘→ → Home / End, ⌘↑ / ⌘↓ → Ctrl+Home / Ctrl+End,
//!   ⌘⌫ in a terminal → Ctrl+U (delete to line start);
//! * NovaOS's own text fields (Помощник, the editor, `nova-edit`): as regular apps, and
//!   ⌘⌫ / ⌘⌦ → Ctrl+Shift+⌫ / ⌦ (delete to the line's start / end);
//! * Files, like Finder: ⌘ + any key → Ctrl + the key (⌘↑ goes up a folder,
//!   ⌘⌫ moves to the trash); while one of its text fields has the keys
//!   (search, a new name), as NovaOS's own text fields.

/// Linux evdev codes.
pub mod ev {
    pub const LEFTCTRL: u32 = 29;
    pub const RIGHTCTRL: u32 = 97;
    pub const LEFTSHIFT: u32 = 42;
    pub const LEFTMETA: u32 = 125;
    pub const RIGHTMETA: u32 = 126;
    pub const N0: u32 = 11;
    pub const MINUS: u32 = 12;
    pub const EQUAL: u32 = 13;
    pub const BACKSPACE: u32 = 14;
    pub const U: u32 = 22;
    pub const DELETE: u32 = 111;
    pub const HOME: u32 = 102;
    pub const UP: u32 = 103;
    pub const LEFT: u32 = 105;
    pub const RIGHT: u32 = 106;
    pub const END: u32 = 107;
    pub const DOWN: u32 = 108;
}

pub fn is_cmd(evdev: u32) -> bool {
    evdev == ev::LEFTMETA
}

/// Who a ⌘ key is re-sent to: what it must look like for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receiver {
    App,
    Terminal,
    /// NovaOS's own text fields: ⌘⌫ and ⌘⌦ delete to the line's ends.
    Fields,
    /// Files: every ⌘ key as Ctrl + the same key.
    Finder,
}

/// The focused window, as far as ⌘ keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focused {
    /// Files; `field`: one of its text fields has the keys (text input is
    /// on for it).
    Files { field: bool },
    /// NovaOS's own text apps: Помощник, the editor.
    Fields,
    Terminal,
    Other,
}

impl Receiver {
    /// Who the focused window is to ⌘ keys.
    pub fn of(focused: Focused) -> Self {
        match focused {
            Focused::Files { field: false } => Receiver::Finder,
            Focused::Files { field: true } | Focused::Fields => Receiver::Fields,
            Focused::Terminal => Receiver::Terminal,
            Focused::Other => Receiver::App,
        }
    }
}

/// What ⌘ + `evdev` is re-sent as to the focused app once no shell
/// shortcut took it: modifiers to hold, then the key.
pub fn cmd_key(evdev: u32, to: Receiver) -> (Vec<u32>, u32) {
    use ev::*;
    let terminal = to == Receiver::Terminal;
    match evdev {
        _ if to == Receiver::Finder => (vec![LEFTCTRL], evdev),
        BACKSPACE | DELETE if to == Receiver::Fields => (vec![LEFTCTRL, LEFTSHIFT], evdev),
        LEFT => (vec![], HOME),
        RIGHT => (vec![], END),
        UP if !terminal => (vec![LEFTCTRL], HOME),
        DOWN if !terminal => (vec![LEFTCTRL], END),
        BACKSPACE if terminal => (vec![LEFTCTRL], U),
        EQUAL | MINUS | N0 if terminal => (vec![LEFTCTRL], evdev),
        _ if terminal => (vec![LEFTCTRL, LEFTSHIFT], evdev),
        _ => (vec![LEFTCTRL], evdev),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_paste_follow_the_app() {
        let c = 46;
        assert_eq!(cmd_key(c, Receiver::App), (vec![ev::LEFTCTRL], c));
        assert_eq!(cmd_key(c, Receiver::Terminal), (vec![ev::LEFTCTRL, ev::LEFTSHIFT], c));
        assert_eq!(cmd_key(ev::EQUAL, Receiver::Terminal), (vec![ev::LEFTCTRL], ev::EQUAL));
        assert_eq!(cmd_key(c, Receiver::Fields), (vec![ev::LEFTCTRL], c));
    }

    #[test]
    fn navigation() {
        let (w, f) = (17, 33);
        assert_eq!(cmd_key(w, Receiver::App), (vec![ev::LEFTCTRL], w), "⌘W closes a tab in apps");
        assert_eq!(cmd_key(f, Receiver::App), (vec![ev::LEFTCTRL], f), "⌘F finds in apps");
        assert_eq!(cmd_key(ev::LEFT, Receiver::App), (vec![], ev::HOME));
        assert_eq!(cmd_key(ev::UP, Receiver::App), (vec![ev::LEFTCTRL], ev::HOME));
        assert_eq!(cmd_key(ev::BACKSPACE, Receiver::Terminal), (vec![ev::LEFTCTRL], ev::U));
    }

    #[test]
    fn text_fields_and_finder() {
        assert_eq!(cmd_key(ev::LEFT, Receiver::Fields), (vec![], ev::HOME), "⌘← to the line's start");
        assert_eq!(cmd_key(ev::DOWN, Receiver::Fields), (vec![ev::LEFTCTRL], ev::END), "⌘↓ to the text's end");
        assert_eq!(cmd_key(ev::BACKSPACE, Receiver::Fields), (vec![ev::LEFTCTRL, ev::LEFTSHIFT], ev::BACKSPACE), "⌘⌫ deletes to the line's start");
        assert_eq!(cmd_key(ev::DELETE, Receiver::Fields), (vec![ev::LEFTCTRL, ev::LEFTSHIFT], ev::DELETE));
        assert_eq!(cmd_key(ev::UP, Receiver::Finder), (vec![ev::LEFTCTRL], ev::UP), "⌘↑ goes up a folder");
        assert_eq!(cmd_key(ev::BACKSPACE, Receiver::Finder), (vec![ev::LEFTCTRL], ev::BACKSPACE), "⌘⌫ to the trash");
    }

    #[test]
    fn a_field_in_files_takes_cmd_keys_as_a_field() {
        assert_eq!(Receiver::of(Focused::Files { field: false }), Receiver::Finder);
        let field = Receiver::of(Focused::Files { field: true });
        assert_eq!(field, Receiver::Fields);
        assert_eq!(cmd_key(ev::LEFT, field), (vec![], ev::HOME), "⌘← in the search field: to its start");
        assert_eq!(cmd_key(ev::BACKSPACE, field), (vec![ev::LEFTCTRL, ev::LEFTSHIFT], ev::BACKSPACE), "⌘⌫ deletes, it trashes nothing");
        assert_eq!(Receiver::of(Focused::Fields), Receiver::Fields);
        assert_eq!(Receiver::of(Focused::Terminal), Receiver::Terminal);
        assert_eq!(Receiver::of(Focused::Other), Receiver::App);
    }
}
