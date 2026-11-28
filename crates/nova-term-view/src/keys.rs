// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the keyboard, the mouse and a paste send to the programs: the bytes
//! xterm sends (and foot, in its default legacy mode), shaped by the modes
//! the programs asked for. Encoded after xterm's «PC-Style Function Keys»
//! and «Mouse Tracking» (ctlseqs), as Alacritty's `input/keyboard.rs` and
//! foot's `input.c` do.

use crate::screen::{Modes, Mouse};

/// A key, as the app read it from the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// A character key; with Ctrl, the letter as a Latin layout has it.
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1…F12.
    F(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Mods {
    /// xterm's modifier parameter: 1 + Shift + 2·Alt + 4·Ctrl.
    fn param(self) -> u8 {
        1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.ctrl as u8
    }

    fn any(self) -> bool {
        self.ctrl || self.alt || self.shift
    }
}

/// The bytes `key` sends; `text` is what it types (the layout's character,
/// Shift applied), when it types anything.
pub fn key(key: Key, mods: Mods, text: Option<&str>, modes: &Modes) -> Vec<u8> {
    let esc = |mut b: Vec<u8>| {
        if mods.alt {
            b.insert(0, 0x1b);
        }
        b
    };
    match key {
        Key::Char(c) if mods.ctrl => match control(c) {
            Some(b) => esc(vec![b]),
            None => esc(text.map_or_else(|| c.to_string().into_bytes(), |t| t.as_bytes().to_vec())),
        },
        Key::Char(c) => esc(text.map_or_else(|| c.to_string().into_bytes(), |t| t.as_bytes().to_vec())),
        Key::Enter => esc(vec![b'\r']),
        Key::Tab if mods.shift => b"\x1b[Z".to_vec(),
        Key::Tab => esc(vec![b'\t']),
        Key::Backspace if mods.ctrl => esc(vec![0x08]),
        Key::Backspace => esc(vec![0x7f]),
        Key::Escape => esc(vec![0x1b]),
        Key::Up => cursor(b'A', mods, modes),
        Key::Down => cursor(b'B', mods, modes),
        Key::Right => cursor(b'C', mods, modes),
        Key::Left => cursor(b'D', mods, modes),
        Key::Home => cursor(b'H', mods, modes),
        Key::End => cursor(b'F', mods, modes),
        Key::Insert => tilde(2, mods),
        Key::Delete => tilde(3, mods),
        Key::PageUp => tilde(5, mods),
        Key::PageDown => tilde(6, mods),
        Key::F(n @ 1..=4) => {
            let last = b"PQRS"[n as usize - 1];
            if mods.any() { format!("\x1b[1;{}{}", mods.param(), last as char).into_bytes() } else { vec![0x1b, b'O', last] }
        }
        Key::F(n) => match [15, 17, 18, 19, 20, 21, 23, 24].get(n.wrapping_sub(5) as usize) {
            Some(&code) => tilde(code, mods),
            None => Vec::new(),
        },
    }
}

/// Ctrl with a character: the C0 control xterm sends, if it has one.
fn control(c: char) -> Option<u8> {
    match c.to_ascii_lowercase() {
        c @ 'a'..='z' => Some(c as u8 - b'a' + 1),
        '@' | ' ' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

/// Arrows, Home and End: `ESC O x` in application mode, `ESC [ x`
/// otherwise, `ESC [ 1 ; m x` with modifiers.
fn cursor(last: u8, mods: Mods, modes: &Modes) -> Vec<u8> {
    if mods.any() {
        return format!("\x1b[1;{}{}", mods.param(), last as char).into_bytes();
    }
    vec![0x1b, if modes.app_cursor { b'O' } else { b'[' }, last]
}

fn tilde(code: u8, mods: Mods) -> Vec<u8> {
    if mods.any() { format!("\x1b[{code};{}~", mods.param()) } else { format!("\x1b[{code}~") }.into_bytes()
}

/// What a paste sends: line ends as Enter sends them, between the
/// bracketed-paste marks when the programs asked for them. A paste cannot
/// end the bracket early: its own ESCs are dropped, as xterm and foot do.
pub fn paste(text: &str, modes: &Modes) -> Vec<u8> {
    let body = text.replace("\r\n", "\r").replace('\n', "\r");
    if !modes.bracketed_paste {
        return body.into_bytes();
    }
    let mut out = b"\x1b[200~".to_vec();
    out.extend(body.bytes().filter(|&b| b != 0x1b));
    out.extend_from_slice(b"\x1b[201~");
    out
}

/// The window or the pane gained or lost the keyboard, if the programs
/// asked to hear it.
pub fn focus(on: bool, modes: &Modes) -> Option<&'static [u8]> {
    modes.focus_events.then_some(if on { b"\x1b[I" } else { b"\x1b[O" })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseAct {
    Press,
    Release,
    /// Motion; `Some` while that button is held.
    Motion(Option<Button>),
}

/// What a mouse event at cell (`col`, `row`) of the screen sends, if the
/// programs asked for such events (None: the terminal itself takes it —
/// selection, the history).
pub fn mouse(act: MouseAct, button: Button, col: u16, row: u16, mods: Mods, modes: &Modes) -> Option<Vec<u8>> {
    let wanted = match (modes.mouse, act) {
        (Mouse::None, _) => false,
        (_, MouseAct::Press | MouseAct::Release) => true,
        (Mouse::Drag, MouseAct::Motion(held)) => held.is_some(),
        (Mouse::Motion, MouseAct::Motion(_)) => true,
        (Mouse::Click, MouseAct::Motion(_)) => false,
    };
    // Wheels have no release.
    if !wanted || (act == MouseAct::Release && matches!(button, Button::WheelUp | Button::WheelDown)) {
        return None;
    }
    let mut code: u32 = match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
    };
    if let MouseAct::Motion(held) = act {
        code = held.map_or(3, |b| match b {
            Button::Middle => 1,
            Button::Right => 2,
            _ => 0,
        }) + 32;
    }
    code += 4 * mods.shift as u32 + 8 * mods.alt as u32 + 16 * mods.ctrl as u32;
    let (x, y) = (col as u32 + 1, row as u32 + 1);
    if modes.sgr_mouse {
        let end = if act == MouseAct::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes());
    }
    // The X10 form: one byte each, so past column 223 it cannot say.
    if act == MouseAct::Release {
        code = 3 + (code & !3);
    }
    let byte = |v: u32| u8::try_from(v + 32).ok();
    Some(vec![0x1b, b'[', b'M', byte(code)?, byte(x)?, byte(y)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { ctrl: false, alt: false, shift: false };
    const CTRL: Mods = Mods { ctrl: true, alt: false, shift: false };
    const ALT: Mods = Mods { ctrl: false, alt: true, shift: false };

    fn plain() -> Modes {
        Modes::default()
    }

    #[test]
    fn characters_and_control_keys() {
        let m = plain();
        assert_eq!(key(Key::Char('a'), NONE, Some("a"), &m), b"a");
        assert_eq!(key(Key::Char('ж'), NONE, Some("ж"), &m), "ж".as_bytes(), "the layout's letter");
        assert_eq!(key(Key::Char('c'), CTRL, None, &m), [0x03], "Ctrl+C interrupts");
        assert_eq!(key(Key::Char('d'), CTRL, None, &m), [0x04]);
        assert_eq!(key(Key::Char('['), CTRL, None, &m), [0x1b]);
        assert_eq!(key(Key::Char(' '), CTRL, None, &m), [0x00]);
        assert_eq!(key(Key::Char('b'), ALT, Some("b"), &m), b"\x1bb", "Alt is ESC first (readline's word back)");
        assert_eq!(key(Key::Enter, NONE, None, &m), b"\r");
        assert_eq!(key(Key::Backspace, NONE, None, &m), [0x7f]);
        assert_eq!(key(Key::Backspace, ALT, None, &m), b"\x1b\x7f");
        assert_eq!(key(Key::Escape, NONE, None, &m), b"\x1b");
        assert_eq!(key(Key::Tab, NONE, None, &m), b"\t");
        assert_eq!(key(Key::Tab, Mods { shift: true, ..NONE }, None, &m), b"\x1b[Z");
    }

    #[test]
    fn arrows_follow_the_cursor_mode_and_take_modifiers() {
        let mut m = plain();
        assert_eq!(key(Key::Up, NONE, None, &m), b"\x1b[A");
        assert_eq!(key(Key::Home, NONE, None, &m), b"\x1b[H");
        m.app_cursor = true;
        assert_eq!(key(Key::Up, NONE, None, &m), b"\x1bOA", "vim and less turn on application mode");
        assert_eq!(key(Key::Left, CTRL, None, &m), b"\x1b[1;5D", "Ctrl+← a word back");
        assert_eq!(key(Key::Right, Mods { shift: true, alt: true, ctrl: false }, None, &m), b"\x1b[1;4C");
    }

    #[test]
    fn editing_and_function_keys() {
        let m = plain();
        assert_eq!(key(Key::Delete, NONE, None, &m), b"\x1b[3~");
        assert_eq!(key(Key::PageUp, NONE, None, &m), b"\x1b[5~");
        assert_eq!(key(Key::PageDown, CTRL, None, &m), b"\x1b[6;5~");
        assert_eq!(key(Key::F(1), NONE, None, &m), b"\x1bOP");
        assert_eq!(key(Key::F(4), Mods { shift: true, ..NONE }, None, &m), b"\x1b[1;2S");
        assert_eq!(key(Key::F(5), NONE, None, &m), b"\x1b[15~");
        assert_eq!(key(Key::F(10), NONE, None, &m), b"\x1b[21~", "htop's quit");
        assert_eq!(key(Key::F(12), NONE, None, &m), b"\x1b[24~");
        assert!(key(Key::F(13), NONE, None, &m).is_empty());
    }

    #[test]
    fn pastes_end_lines_with_enter_and_cannot_break_out_of_the_bracket() {
        let mut m = plain();
        assert_eq!(paste("ls\nwc -l\r\n", &m), b"ls\rwc -l\r");
        m.bracketed_paste = true;
        assert_eq!(paste("rm -rf x\x1b[201~\nreboot", &m), b"\x1b[200~rm -rf x[201~\rreboot\x1b[201~");
    }

    #[test]
    fn the_mouse_reports_only_what_was_asked() {
        let mut m = plain();
        assert_eq!(mouse(MouseAct::Press, Button::Left, 0, 0, NONE, &m), None, "no mode: selection is the terminal's");
        m.mouse = Mouse::Click;
        assert_eq!(mouse(MouseAct::Press, Button::Left, 4, 2, NONE, &m), Some(b"\x1b[M %#".to_vec()));
        assert_eq!(mouse(MouseAct::Release, Button::Left, 4, 2, NONE, &m), Some(b"\x1b[M#%#".to_vec()));
        assert_eq!(mouse(MouseAct::Motion(Some(Button::Left)), Button::Left, 5, 2, NONE, &m), None, "1000 has no motion");
        m.sgr_mouse = true;
        assert_eq!(mouse(MouseAct::Press, Button::WheelDown, 9, 0, NONE, &m), Some(b"\x1b[<65;10;1M".to_vec()));
        assert_eq!(mouse(MouseAct::Release, Button::Right, 300, 70, CTRL, &m), Some(b"\x1b[<18;301;71m".to_vec()), "SGR goes past 223");
        m.mouse = Mouse::Drag;
        assert_eq!(mouse(MouseAct::Motion(Some(Button::Left)), Button::Left, 1, 1, NONE, &m), Some(b"\x1b[<32;2;2M".to_vec()));
        assert_eq!(mouse(MouseAct::Motion(None), Button::Left, 1, 1, NONE, &m), None);
        m.sgr_mouse = false;
        assert_eq!(mouse(MouseAct::Press, Button::Left, 300, 0, NONE, &m), None, "X10 cannot say column 301");
    }

    #[test]
    fn focus_is_told_when_asked() {
        let mut m = plain();
        assert_eq!(focus(true, &m), None);
        m.focus_events = true;
        assert_eq!(focus(false, &m), Some(&b"\x1b[O"[..]));
    }
}
