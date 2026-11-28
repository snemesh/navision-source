// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keys of a text field, as macOS and Linux fields take them: ⌘ or Ctrl
//! with a letter selects all, copies, cuts, pastes, undoes and redoes;
//! arrows with ⌥ or Ctrl go by words; Home and End to the ends of a line,
//! with ⌘ or Ctrl to the ends of the text; Shift extends the selection.
//!
//! One table serves both keyboards because NovaOS's macOS mode sends ⌘
//! letters as Ctrl, ⌘← ⌘→ as Home and End, ⌘↑ ⌘↓ as Ctrl+Home and Ctrl+End,
//! and ⌘⌫ as Ctrl+Shift+⌫ (delete to the line's start, as Linux browsers
//! have it). Letters count by their key, so a Russian layout works too.

use crate::motion::Motion;

/// A key as a text field sees it; letters and other characters come in the
/// layout the user types in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Backspace,
    Delete,
    /// The app's to decide: send, a new line.
    Enter,
    Escape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    /// Ctrl, Super or ⌘ (the compositor sends ⌘ as Ctrl in macOS mode).
    pub cmd: bool,
    /// Alt, ⌥ on a Mac.
    pub alt: bool,
    pub shift: bool,
}

/// What a key does to a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Move the caret; a selection goes.
    Move(Motion),
    /// Move the end of the selection (Shift).
    Select(Motion),
    /// Delete the selection, else up to where the motion goes.
    Delete(Motion),
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
}

/// The command `key` with `mods` gives a field; None for keys that type
/// (the app inserts their text) and keys that are the app's.
pub fn command(key: Key, mods: Mods) -> Option<Command> {
    use Motion::*;
    let by_word = mods.cmd || mods.alt;
    let motion = match key {
        Key::Left if by_word => WordLeft,
        Key::Right if by_word => WordRight,
        Key::Left => Left,
        Key::Right => Right,
        Key::Up | Key::Home if mods.cmd => Start,
        Key::Down | Key::End if mods.cmd => End,
        Key::Up => Up,
        Key::Down => Down,
        Key::Home => LineStart,
        Key::End => LineEnd,
        Key::Backspace | Key::Delete => return Some(Command::Delete(deletion(key == Key::Backspace, mods))),
        Key::Char(c) if mods.cmd => return shortcut(latin(c), mods.shift),
        Key::Char(_) | Key::Enter | Key::Escape => return None,
    };
    Some(if mods.shift { Command::Select(motion) } else { Command::Move(motion) })
}

/// How far Backspace (`back`) or Delete reaches: to the line's start or end
/// with ⌘ and Shift, a word with ⌥ or Ctrl, else a letter.
fn deletion(back: bool, mods: Mods) -> Motion {
    match (back, mods.cmd && mods.shift, mods.cmd || mods.alt) {
        (true, true, _) => Motion::LineStart,
        (false, true, _) => Motion::LineEnd,
        (true, _, true) => Motion::WordLeft,
        (false, _, true) => Motion::WordRight,
        (true, ..) => Motion::Left,
        (false, ..) => Motion::Right,
    }
}

/// ⌘ or Ctrl with a letter, the letter as on a Latin layout.
fn shortcut(letter: char, shift: bool) -> Option<Command> {
    Some(match letter {
        'a' => Command::SelectAll,
        'c' => Command::Copy,
        'x' => Command::Cut,
        'v' => Command::Paste,
        'z' if shift => Command::Redo,
        'z' => Command::Undo,
        'y' => Command::Redo,
        _ => return None,
    })
}

/// The letter of a shortcut as a Latin layout has it, lower case: `Ф` is
/// `a` (the same key), `F` is `f`.
pub fn latin(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    crate::layout::us_key(c).unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Motion::*;

    const NONE: Mods = Mods { cmd: false, alt: false, shift: false };
    const CMD: Mods = Mods { cmd: true, alt: false, shift: false };
    const ALT: Mods = Mods { cmd: false, alt: true, shift: false };
    const SHIFT: Mods = Mods { cmd: false, alt: false, shift: true };
    const CMD_SHIFT: Mods = Mods { cmd: true, alt: false, shift: true };
    const ALT_SHIFT: Mods = Mods { cmd: false, alt: true, shift: true };

    #[test]
    fn letters_with_cmd_on_a_latin_or_a_russian_layout() {
        for c in ['a', 'A', 'ф', 'Ф'] {
            assert_eq!(command(Key::Char(c), CMD), Some(Command::SelectAll), "{c}");
        }
        assert_eq!(command(Key::Char('с'), CMD), Some(Command::Copy));
        assert_eq!(command(Key::Char('ч'), CMD), Some(Command::Cut));
        assert_eq!(command(Key::Char('м'), CMD), Some(Command::Paste));
        assert_eq!(command(Key::Char('z'), CMD), Some(Command::Undo));
        assert_eq!(command(Key::Char('Z'), CMD_SHIFT), Some(Command::Redo), "⌘⇧Z");
        assert_eq!(command(Key::Char('Я'), CMD_SHIFT), Some(Command::Redo));
        assert_eq!(command(Key::Char('y'), CMD), Some(Command::Redo), "Ctrl+Y on Linux");
        assert_eq!(command(Key::Char('n'), CMD), None, "the app's");
        assert_eq!(command(Key::Char('a'), NONE), None, "typing");
        assert_eq!(command(Key::Enter, CMD), None);
    }

    #[test]
    fn arrows_by_letters_words_lines_and_the_text() {
        assert_eq!(command(Key::Left, NONE), Some(Command::Move(Left)));
        assert_eq!(command(Key::Left, ALT), Some(Command::Move(WordLeft)), "⌥←");
        assert_eq!(command(Key::Right, CMD), Some(Command::Move(WordRight)), "Ctrl+→");
        assert_eq!(command(Key::Home, NONE), Some(Command::Move(LineStart)), "⌘← arrives as Home");
        assert_eq!(command(Key::End, SHIFT), Some(Command::Select(LineEnd)), "⌘⇧→");
        assert_eq!(command(Key::Home, CMD), Some(Command::Move(Start)), "⌘↑ arrives as Ctrl+Home");
        assert_eq!(command(Key::Down, CMD_SHIFT), Some(Command::Select(End)));
        assert_eq!(command(Key::Up, SHIFT), Some(Command::Select(Up)));
        assert_eq!(command(Key::Left, ALT_SHIFT), Some(Command::Select(WordLeft)), "⌥⇧←");
    }

    #[test]
    fn deletions_reach_a_letter_a_word_or_the_line() {
        assert_eq!(command(Key::Backspace, NONE), Some(Command::Delete(Left)));
        assert_eq!(command(Key::Delete, NONE), Some(Command::Delete(Right)));
        assert_eq!(command(Key::Backspace, ALT), Some(Command::Delete(WordLeft)), "⌥⌫");
        assert_eq!(command(Key::Backspace, CMD), Some(Command::Delete(WordLeft)), "Ctrl+⌫");
        assert_eq!(command(Key::Delete, ALT), Some(Command::Delete(WordRight)));
        assert_eq!(command(Key::Backspace, CMD_SHIFT), Some(Command::Delete(LineStart)), "⌘⌫ arrives as Ctrl+Shift+⌫");
        assert_eq!(command(Key::Delete, CMD_SHIFT), Some(Command::Delete(LineEnd)));
        assert_eq!(command(Key::Backspace, SHIFT), Some(Command::Delete(Left)));
    }

    #[test]
    fn latin_letters_by_key() {
        assert_eq!(latin('Ф'), 'a');
        assert_eq!(latin('V'), 'v');
        assert_eq!(latin('і'), 's');
        assert_eq!(latin('1'), '1');
    }
}
