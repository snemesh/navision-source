// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a terminal byte stream is made of, a unit at a time: a letter
//! (shown, so it costs a beat of typing), something that only shapes the
//! flow of text (newlines, colours, titles, prompt marks, mode switches
//! such as bracketed paste), something that redraws the line the cursor is
//! on (the shell's line editor, a progress bar), or something that draws
//! the screen (cursor moves, erasing, scrolling, the alternate screen,
//! synchronized updates). Text is typed; drawing is not — a program that
//! draws its screen (vim, htop, Claude Code's interface) would flicker and
//! lag if it were.

/// What a unit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Letter,
    Flow,
    /// Erasing to the end of the line, or going up to the line above: the
    /// line is being redrawn — bash's readline does so on Enter (`\r\e[K`)
    /// when a key is bound to a command (`session/bashrc`), progress bars on
    /// every step. Only that line goes at once, not what follows it.
    Line,
    Draw,
    /// The alternate screen comes, and goes (full-screen programs).
    AltOn,
    AltOff,
    /// The shell's prompt starts, and ends (OSC 133 A and B, which
    /// `session/bashrc` puts around it): the same every time, so it is
    /// shown whole rather than typed.
    PromptOn,
    PromptOff,
}

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;

/// The unit at the start of `b` (not empty): its length and kind; `None`
/// when it is cut off at the end of `b` and more is to come.
pub fn unit(b: &[u8]) -> Option<(usize, Kind)> {
    let first = *b.first()?;
    match first {
        ESC => escape(b),
        b'\x08' => Some((1, Kind::Draw)),
        0..=0x1f | 0x7f => Some((1, Kind::Flow)),
        0x20..=0x7e => Some((1, Kind::Letter)),
        0xc0..=0xdf => utf8(b, 2),
        0xe0..=0xef => utf8(b, 3),
        0xf0..=0xf7 => utf8(b, 4),
        // A stray continuation byte or one no UTF-8 starts with.
        _ => Some((1, Kind::Flow)),
    }
}

fn utf8(b: &[u8], n: usize) -> Option<(usize, Kind)> {
    (b.len() >= n).then_some((n, Kind::Letter))
}

fn escape(b: &[u8]) -> Option<(usize, Kind)> {
    match *b.get(1)? {
        b'[' => csi(b),
        b']' => string_end(b).map(|n| (n, osc_kind(&b[2..n]))),
        b'P' | b'X' | b'^' | b'_' => string_end(b).map(|n| (n, Kind::Draw)),
        // A charset (ESC ( B): intermediates, then a final byte.
        0x20..=0x2f => {
            let end = b[2..].iter().position(|&c| !(0x20..=0x2f).contains(&c))? + 2;
            Some((end + 1, Kind::Flow))
        }
        // Keypad modes.
        b'=' | b'>' => Some((2, Kind::Flow)),
        // Save and restore the cursor, index, reset…
        _ => Some((2, Kind::Draw)),
    }
}

/// A control sequence: parameters, intermediates, a final byte.
fn csi(b: &[u8]) -> Option<(usize, Kind)> {
    let mut i = 2;
    loop {
        let c = *b.get(i)?;
        i += 1;
        match c {
            0x20..=0x3f => continue,
            0x40..=0x7e => return Some((i, csi_kind(&b[2..i - 1], c))),
            // Anything else ends a malformed sequence where it is.
            _ => return Some((i, Kind::Draw)),
        }
    }
}

fn csi_kind(params: &[u8], last: u8) -> Kind {
    match (last, params) {
        (b'm', _) => return Kind::Flow,
        (b'K', b"" | b"0") => return Kind::Line,
        (b'A', _) if params.iter().all(u8::is_ascii_digit) => return Kind::Line,
        _ => {}
    }
    let Some(modes) = params.strip_prefix(b"?") else { return Kind::Draw };
    if last != b'h' && last != b'l' {
        return Kind::Draw;
    }
    let mut kind = Kind::Flow;
    for mode in modes.split(|&c| c == b';') {
        match mode {
            b"1049" | b"1047" | b"47" => return if last == b'h' { Kind::AltOn } else { Kind::AltOff },
            // A synchronized update: the screen is being drawn.
            b"2026" => kind = Kind::Draw,
            _ => {}
        }
    }
    kind
}

/// An operating system command: a prompt mark, or only the flow of text
/// (a title, a link, the other marks).
fn osc_kind(body: &[u8]) -> Kind {
    let mark = |m: &[u8]| body.strip_prefix(m).is_some_and(|rest| matches!(rest.first(), Some(b';' | &BEL | &ESC)));
    if mark(b"133;A") {
        Kind::PromptOn
    } else if mark(b"133;B") {
        Kind::PromptOff
    } else {
        Kind::Flow
    }
}

/// Where a string (OSC, DCS…) ends: after BEL or ST (ESC \).
fn string_end(b: &[u8]) -> Option<usize> {
    let mut i = 2;
    while i < b.len() {
        match b[i] {
            BEL => return Some(i + 1),
            ESC if b.get(i + 1) == Some(&b'\\') => return Some(i + 2),
            ESC if i + 1 == b.len() => return None,
            _ => i += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(mut b: &[u8]) -> Vec<Kind> {
        let mut out = Vec::new();
        while let Some((n, k)) = unit(b) {
            out.push(k);
            b = &b[n..];
            if b.is_empty() {
                break;
            }
        }
        out
    }

    #[test]
    fn letters_and_the_flow_of_text() {
        use Kind::*;
        assert_eq!(kinds(b"ab\r\n\t"), [Letter, Letter, Flow, Flow, Flow]);
        assert_eq!(kinds("ёж✓🙂".as_bytes()), [Letter, Letter, Letter, Letter]);
        assert_eq!(kinds(b"\x1b[1;32mok\x1b[0m"), [Flow, Letter, Letter, Flow]);
        assert_eq!(kinds(b"\x1b]0;title\x07\x1b]133;C\x1b\\"), [Flow, Flow], "titles and output marks");
        assert_eq!(kinds(b"\x1b]133;A\x07$ \x1b]133;B\x1b\\\x1b]133;AB\x07"), [PromptOn, Letter, Letter, PromptOff, Flow], "the prompt");
        assert_eq!(kinds(b"\x1b[?2004l\x1b[?25h\x1b(B"), [Flow, Flow, Flow], "bracketed paste, cursor, charset");
    }

    #[test]
    fn drawing_the_screen() {
        use Kind::*;
        assert_eq!(kinds(b"\x1b[2K\x1b[1B\x1b[H\x1b[J\x1b[5;10r"), [Draw; 5]);
        assert_eq!(kinds(b"\x1b7\x1b8\x08"), [Draw; 3]);
        assert_eq!(kinds(b"\x1b[?2026h"), [Draw], "a synchronized update");
        assert_eq!(kinds(b"\x1b[6n\x1b[c"), [Draw, Draw], "questions to the terminal go at once");
        assert_eq!(kinds(b"\x1b[?1049h\x1b[?1049l\x1b[?47h"), [AltOn, AltOff, AltOn]);
        assert_eq!(kinds(b"\x1bPq#0\x1b\\"), [Draw], "sixels");
    }

    #[test]
    fn redrawing_the_line() {
        use Kind::*;
        // What readline writes on Enter when Enter is bound to a command.
        assert_eq!(kinds(b"\r\x1b[K\r\x1b[A\x1b[K\r"), [Flow, Line, Flow, Line, Line, Flow]);
        assert_eq!(kinds(b"\x1b[0K\x1b[3A"), [Line, Line]);
        assert_eq!(kinds(b"\x1b[1K\x1b[?25A"), [Draw, Draw], "not the end of the line; not a plain move up");
    }

    #[test]
    fn a_unit_cut_off_waits_for_the_rest() {
        for cut in [&b"\x1b"[..], b"\x1b[1;3", b"\x1b]0;tit", b"\x1b]0;x\x1b", b"\x1b(", "ж".as_bytes().split_at(1).0] {
            assert_eq!(unit(cut), None, "{cut:?}");
        }
    }
}
