// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Draw a kept screen into a new terminal: the history first (it scrolls up
//! into foot's own scrollback), then the screen, the alternate screen of a
//! full-screen program, the cursor, and the modes the programs had set
//! (mouse, bracketed paste, keypad, kitty keyboard, cursor style), the
//! title and changed colours.

use alacritty_terminal::{
    grid::{Dimensions, Grid},
    index::{Column, Line},
    term::{
        cell::{Cell, Flags, Hyperlink},
        color::COUNT,
        Term, TermMode,
    },
    vte::ansi::{Color, CursorShape, CursorStyle, NamedColor},
};
use std::io::Write;

pub fn redraw<T>(term: &mut Term<T>, title: &str, default_cursor: CursorStyle) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 * 1024);
    // Start clean, scrollback included: the history comes again below.
    out.extend_from_slice(b"\x1b[0m\x1b[H\x1b[2J\x1b[3J");
    let mode = *term.mode();
    if mode.contains(TermMode::ALT_SCREEN) {
        // The main screen is behind the alternate one; `swap_alt` back
        // resets the alternate grid, which is put back as it was.
        let alt = term.grid().clone();
        term.swap_alt();
        lines(&mut out, term.grid());
        let cursor = term.grid().cursor.point;
        let _ = write!(out, "\x1b[{};{}H", cursor.line.0 + 1, cursor.column.0 + 1);
        term.swap_alt();
        *term.grid_mut() = alt;
        // The terminal saves this cursor to return to when the program leaves.
        out.extend_from_slice(b"\x1b[?1049h");
        screen(&mut out, term.grid());
    } else {
        lines(&mut out, term.grid());
    }
    if mode.contains(TermMode::ORIGIN) {
        out.extend_from_slice(b"\x1b[?6h");
    }
    cursor(&mut out, term.grid());
    modes(&mut out, mode);
    let style = term.cursor_style();
    if style != default_cursor {
        let n = match style.shape {
            CursorShape::Block | CursorShape::HollowBlock => 1,
            CursorShape::Underline => 3,
            CursorShape::Beam => 5,
            CursorShape::Hidden => 0,
        };
        if n > 0 {
            let _ = write!(out, "\x1b[{} q", n + !style.blinking as u8);
        }
    }
    if !title.is_empty() {
        let _ = write!(out, "\x1b]2;{title}\x1b\\");
    }
    colors(&mut out, term);
    out
}

/// History and screen, top to bottom, one after another: lines the screen
/// cannot hold scroll into the terminal's history, as they once did.
fn lines(out: &mut Vec<u8>, grid: &Grid<Cell>) {
    let mut pen = Pen::default();
    let top = -(grid.history_size() as i32);
    let bottom = grid.screen_lines() as i32 - 1;
    for line in top..=bottom {
        let wrapped = row(out, grid, Line(line), &mut pen);
        if line < bottom && !wrapped {
            pen.reset(out);
            out.extend_from_slice(b"\r\n");
        }
    }
    pen.reset(out);
}

/// The alternate screen: every line in its place, nothing scrolls.
fn screen(out: &mut Vec<u8>, grid: &Grid<Cell>) {
    let mut pen = Pen::default();
    for line in 0..grid.screen_lines() as i32 {
        let _ = write!(out, "\x1b[{};1H", line + 1);
        row(out, grid, Line(line), &mut pen);
    }
    pen.reset(out);
}

/// One line's cells; whether it goes on into the next line.
fn row(out: &mut Vec<u8>, grid: &Grid<Cell>, line: Line, pen: &mut Pen) -> bool {
    let row = &grid[line];
    let cols = grid.columns();
    let wrapped = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
    // A wrapped line is written whole, so the terminal wraps it too;
    // others end at their last visible cell.
    let end = if wrapped { cols } else { (0..cols).rev().find(|&c| !blank(&row[Column(c)])).map_or(0, |c| c + 1) };
    for col in 0..end {
        cell(out, &row[Column(col)], pen);
    }
    wrapped
}

fn cell(out: &mut Vec<u8>, cell: &Cell, pen: &mut Pen) {
    if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
        return;
    }
    pen.set(out, Pen::of(cell));
    let mut buf = [0; 4];
    out.extend_from_slice(cell.c.encode_utf8(&mut buf).as_bytes());
    for &c in cell.zerowidth().into_iter().flatten() {
        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
    }
}

fn blank(cell: &Cell) -> bool {
    let shown = Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT;
    cell.c == ' ' && cell.bg == Color::Named(NamedColor::Background) && !cell.flags.intersects(shown) && cell.hyperlink().is_none()
}

/// The cursor where it was, with the colours the next text gets. A cursor
/// waiting at the right edge to wrap is put there by writing its cell again.
fn cursor(out: &mut Vec<u8>, grid: &Grid<Cell>) {
    let c = &grid.cursor;
    let line = c.point.line.0.max(0);
    let col = c.point.column.0.min(grid.columns() - 1);
    let _ = write!(out, "\x1b[{};{}H", line + 1, col + 1);
    let mut pen = Pen::default();
    if c.input_needs_wrap {
        cell(out, &grid[Line(line)][Column(col)], &mut pen);
    }
    pen.reset(out);
    pen.set(out, Pen::of(&c.template));
    // The pen of the cursor stays on: the programs write with it next.
}

fn modes(out: &mut Vec<u8>, mode: TermMode) {
    let private = [
        (TermMode::APP_CURSOR, 1),
        (TermMode::MOUSE_REPORT_CLICK, 1000),
        (TermMode::MOUSE_DRAG, 1002),
        (TermMode::MOUSE_MOTION, 1003),
        (TermMode::FOCUS_IN_OUT, 1004),
        (TermMode::UTF8_MOUSE, 1005),
        (TermMode::SGR_MOUSE, 1006),
        (TermMode::BRACKETED_PASTE, 2004),
    ];
    for (flag, n) in private {
        if mode.contains(flag) {
            let _ = write!(out, "\x1b[?{n}h");
        }
    }
    let defaults = [(TermMode::SHOW_CURSOR, 25), (TermMode::LINE_WRAP, 7), (TermMode::ALTERNATE_SCROLL, 1007)];
    for (flag, n) in defaults {
        if !mode.contains(flag) {
            let _ = write!(out, "\x1b[?{n}l");
        }
    }
    if mode.contains(TermMode::APP_KEYPAD) {
        out.extend_from_slice(b"\x1b=");
    }
    if mode.contains(TermMode::INSERT) {
        out.extend_from_slice(b"\x1b[4h");
    }
    if mode.contains(TermMode::LINE_FEED_NEW_LINE) {
        out.extend_from_slice(b"\x1b[20h");
    }
    let kitty = [
        TermMode::DISAMBIGUATE_ESC_CODES,
        TermMode::REPORT_EVENT_TYPES,
        TermMode::REPORT_ALTERNATE_KEYS,
        TermMode::REPORT_ALL_KEYS_AS_ESC,
        TermMode::REPORT_ASSOCIATED_TEXT,
    ];
    let flags: u8 = kitty.iter().enumerate().filter(|(_, f)| mode.contains(**f)).map(|(i, _)| 1 << i).sum();
    if flags != 0 {
        let _ = write!(out, "\x1b[={flags};1u");
    }
}

/// Palette entries and default colours the programs changed (OSC 4, 10–12).
fn colors<T>(out: &mut Vec<u8>, term: &Term<T>) {
    let colors = term.colors();
    for i in 0..COUNT {
        let Some(c) = colors[i] else { continue };
        let rgb = format!("rgb:{:02x}/{:02x}/{:02x}", c.r, c.g, c.b);
        let _ = match i {
            0..=255 => write!(out, "\x1b]4;{i};{rgb}\x1b\\"),
            256..=258 => write!(out, "\x1b]{};{rgb}\x1b\\", 10 + i - 256),
            _ => Ok(()),
        };
    }
}

/// What a cell looks like besides its character; written as SGR and OSC 8
/// only where it changes.
#[derive(Clone, PartialEq)]
struct Pen {
    fg: Color,
    bg: Color,
    flags: Flags,
    underline: Option<Color>,
    link: Option<Hyperlink>,
}

impl Default for Pen {
    fn default() -> Self {
        Self { fg: Color::Named(NamedColor::Foreground), bg: Color::Named(NamedColor::Background), flags: Flags::empty(), underline: None, link: None }
    }
}

impl Pen {
    const STYLE: Flags = Flags::BOLD.union(Flags::DIM).union(Flags::ITALIC).union(Flags::ALL_UNDERLINES).union(Flags::INVERSE).union(Flags::HIDDEN).union(Flags::STRIKEOUT);

    fn of(cell: &Cell) -> Self {
        Self { fg: cell.fg, bg: cell.bg, flags: cell.flags & Self::STYLE, underline: cell.underline_color(), link: cell.hyperlink() }
    }

    fn reset(&mut self, out: &mut Vec<u8>) {
        self.set(out, Pen::default());
    }

    fn set(&mut self, out: &mut Vec<u8>, to: Pen) {
        if *self == to {
            return;
        }
        if self.link != to.link {
            match &to.link {
                Some(l) => {
                    let _ = write!(out, "\x1b]8;id={};{}\x1b\\", l.id(), l.uri());
                }
                None => out.extend_from_slice(b"\x1b]8;;\x1b\\"),
            }
        }
        if (self.fg, self.bg, self.flags, self.underline) != (to.fg, to.bg, to.flags, to.underline) {
            out.extend_from_slice(b"\x1b[0");
            let styles = [
                (Flags::BOLD, ";1"),
                (Flags::DIM, ";2"),
                (Flags::ITALIC, ";3"),
                (Flags::UNDERLINE, ";4"),
                (Flags::DOUBLE_UNDERLINE, ";4:2"),
                (Flags::UNDERCURL, ";4:3"),
                (Flags::DOTTED_UNDERLINE, ";4:4"),
                (Flags::DASHED_UNDERLINE, ";4:5"),
                (Flags::INVERSE, ";7"),
                (Flags::HIDDEN, ";8"),
                (Flags::STRIKEOUT, ";9"),
            ];
            for (flag, sgr) in styles {
                if to.flags.contains(flag) {
                    out.extend_from_slice(sgr.as_bytes());
                }
            }
            color(out, to.fg, 30, 90, 38);
            color(out, to.bg, 40, 100, 48);
            if let Some(c) = to.underline {
                color(out, c, 58, 58, 58);
            }
            out.push(b'm');
        }
        *self = to;
    }
}

/// `;N` for a colour: `base + n` for the eight, `bright + n` for their
/// bright kin, `ext;5;i` and `ext;2;r;g;b` for the rest. Default colours
/// need nothing after a reset.
fn color(out: &mut Vec<u8>, color: Color, base: u8, bright: u8, ext: u8) {
    let _ = match color {
        Color::Named(n) if (n as usize) < 8 && base != ext => write!(out, ";{}", base as usize + n as usize),
        Color::Named(n) if (n as usize) < 16 && base != ext => write!(out, ";{}", bright as usize + n as usize - 8),
        Color::Named(n) if (n as usize) < 16 => write!(out, ";{ext}:5:{}", n as usize),
        Color::Named(_) => Ok(()),
        Color::Indexed(i) if ext == 58 => write!(out, ";58:5:{i}"),
        Color::Indexed(i) => write!(out, ";{ext};5;{i}"),
        Color::Spec(c) if ext == 58 => write!(out, ";58:2::{}:{}:{}", c.r, c.g, c.b),
        Color::Spec(c) => write!(out, ";{ext};2;{};{};{}", c.r, c.g, c.b),
    };
}

#[cfg(test)]
mod tests {
    use crate::screen::Screen;
    use alacritty_terminal::{
        grid::Dimensions,
        index::{Column, Line},
    };

    /// Draw `s` into a fresh screen of its size, as a new foot would.
    fn replay(s: &mut Screen) -> Screen {
        let (cols, rows) = s.size();
        let mut copy = Screen::new(cols, rows);
        copy.feed(&s.redraw());
        copy
    }

    fn same(a: &Screen, b: &Screen) {
        assert_eq!(a.text(super::super::HISTORY), b.text(super::super::HISTORY));
        let (ga, gb) = (a.term.grid(), b.term.grid());
        assert_eq!(ga.cursor.point, gb.cursor.point, "cursor");
        assert_eq!(ga.cursor.template, gb.cursor.template, "pen");
        for line in -(ga.history_size() as i32)..ga.screen_lines() as i32 {
            for col in 0..ga.columns() {
                let (ca, cb) = (&ga[Line(line)][Column(col)], &gb[Line(line)][Column(col)]);
                assert_eq!((ca.c, ca.fg, ca.bg, ca.flags), (cb.c, cb.fg, cb.bg, cb.flags), "cell {line}:{col}");
            }
        }
        assert_eq!(a.term.mode(), b.term.mode(), "modes");
    }

    #[test]
    fn colours_history_and_cursor_come_back() {
        let mut s = Screen::new(12, 3);
        s.feed(b"\x1b[1;31mred\x1b[0m plain\r\n\x1b[48;5;22m bg \x1b[0m\r\n\x1b[38;2;1;2;3mrgb\x1b[4m\r\nmore\r\nlast");
        let copy = replay(&mut s);
        same(&s, &copy);
        assert_eq!(copy.term.grid().history_size(), 2, "lines above the screen are history again");
    }

    #[test]
    fn wrapped_lines_wrap_again() {
        let mut s = Screen::new(5, 3);
        s.feed("abcdefgh\r\nшироко日本語".as_bytes());
        let copy = replay(&mut s);
        same(&s, &copy);
    }

    #[test]
    fn a_cursor_at_the_edge_still_wraps_next() {
        let mut s = Screen::new(5, 3);
        s.feed(b"abcde");
        let mut copy = replay(&mut s);
        same(&s, &copy);
        s.feed(b"f");
        copy.feed(b"f");
        same(&s, &copy);
    }

    #[test]
    fn a_full_screen_program_is_drawn_over_the_main_screen() {
        let mut s = Screen::new(10, 3);
        s.feed(b"$ vim\r\n\x1b[?1049h\x1b[?1h\x1b=\x1b[?1002h\x1b[?1006h\x1b[?2004h\x1b[2 q\x1b[>1u\x1b[H~\r\n~ file\x1b[3;4H");
        let mut copy = replay(&mut s);
        same(&s, &copy);
        // Leaving the program shows the main screen and its cursor again.
        s.feed(b"\x1b[?1049l");
        copy.feed(b"\x1b[?1049l");
        same(&s, &copy);
        assert_eq!(s.text(0), "$ vim");
        assert!(s.redraw().windows(8).all(|w| w != b"\x1b[?1049h"), "back on the main screen");
    }

    #[test]
    fn titles_links_and_hidden_cursors() {
        let mut s = Screen::new(20, 2);
        s.feed(b"\x1b]2;~/src\x07\x1b]8;id=x;https://e.org\x1b\\link\x1b]8;;\x1b\\ \x1b[?25l");
        let out = s.redraw();
        let out = String::from_utf8_lossy(&out);
        assert!(out.contains("\x1b]2;~/src\x1b\\"), "{out:?}");
        assert!(out.contains("\x1b]8;id=x;https://e.org\x1b\\link\x1b]8;;\x1b\\"), "{out:?}");
        assert!(out.contains("\x1b[?25l"));
        assert!(!out.contains(" q"), "foot's own cursor stays");
    }
}
