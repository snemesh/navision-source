// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`Screen`] over `alacritty_terminal`, the emulator of Alacritty that Zed
//! and Lapce embed and that `nova-keeper` already keeps its copy of the
//! screen with: 256 colours and truecolor, the alternate screen, mouse and
//! bracketed-paste modes, wide characters, history that rewraps on resize.

use crate::screen::{Color, Cursor, CursorShape, Modes, Mouse, Row, Run, Screen, Spot, Style, View};
use alacritty_terminal::{
    event::{Event, EventListener},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point},
    term::{cell::Flags, Config, Term, TermMode},
    vte::ansi::{self, CursorShape as Shape, CursorStyle, NamedColor, Processor, Timeout},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// Lines of history kept above the screen: foot's own (`session/foot.ini`,
/// `[scrollback] lines`), so a terminal in Помощник scrolls back as far as
/// one in a window. Alacritty keeps it as rows of cells (24 bytes a cell:
/// some 50 MB for a full 100-column history), allocated as lines arrive.
pub const HISTORY: usize = 20_000;

/// NovaOS terminals' cursor (`session/foot.ini`): a blinking beam.
const CURSOR: CursorStyle = CursorStyle { shape: Shape::Beam, blinking: true };

pub struct Alacritty {
    term: Term<Events>,
    parser: Processor<NoSync>,
    events: Events,
}

impl Alacritty {
    pub fn new(cols: u16, rows: u16) -> Self {
        // No kitty keyboard: the keys are encoded the classic xterm way
        // (`crate::keys`), so programs must not be told otherwise.
        let config = Config { scrolling_history: HISTORY, default_cursor_style: CURSOR, kitty_keyboard: false, ..Config::default() };
        let events = Events::default();
        let term = Term::new(config, &Size::new(cols, rows), events.clone());
        Self { term, parser: Processor::new(), events }
    }

    fn style(&self, cell: &alacritty_terminal::term::cell::Cell) -> Style {
        let f = cell.flags;
        Style {
            fg: self.color(cell.fg),
            bg: self.color(cell.bg),
            bold: f.contains(Flags::BOLD),
            italic: f.contains(Flags::ITALIC),
            dim: f.contains(Flags::DIM),
            underline: f.intersects(Flags::ALL_UNDERLINES),
            strike: f.contains(Flags::STRIKEOUT),
            inverse: f.contains(Flags::INVERSE),
        }
    }

    /// A colour as the app's palette will take it; one the programs set
    /// themselves (OSC 4) comes as it is.
    fn color(&self, c: ansi::Color) -> Color {
        let index = match c {
            ansi::Color::Spec(rgb) => return Color::Rgb(rgb.r, rgb.g, rgb.b),
            ansi::Color::Indexed(i) => i as usize,
            ansi::Color::Named(n) => match n {
                NamedColor::Foreground | NamedColor::Background | NamedColor::BrightForeground | NamedColor::DimForeground | NamedColor::Cursor => return Color::Default,
                // Dim colours are the normal ones with the dim flag.
                n if (n as usize) >= NamedColor::DimBlack as usize => n as usize - NamedColor::DimBlack as usize,
                n => n as usize,
            },
        };
        match self.term.colors()[index] {
            Some(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
            None => Color::Index(index as u8),
        }
    }

    fn point(&self, at: Spot) -> Point {
        let grid = self.term.grid();
        let top = -(grid.history_size() as i32);
        let line = at.line.clamp(top, grid.screen_lines() as i32 - 1);
        Point::new(Line(line), Column((at.col as usize).min(grid.columns() - 1)))
    }
}

impl Screen for Alacritty {
    fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        let size = Size::new(cols, rows);
        if (size.cols, size.rows) != (self.term.columns(), self.term.screen_lines()) {
            self.term.resize(size);
        }
    }

    fn size(&self) -> (u16, u16) {
        (self.term.columns() as u16, self.term.screen_lines() as u16)
    }

    fn view(&self) -> View {
        let grid = self.term.grid();
        let (cols, offset) = (grid.columns(), grid.display_offset());
        let mut rows = Vec::with_capacity(grid.screen_lines());
        for r in 0..grid.screen_lines() {
            let line = &grid[Line(r as i32 - offset as i32)];
            let mut runs: Vec<Run> = Vec::new();
            // The last run is a wide character's: nothing joins it.
            let mut sealed = false;
            for c in 0..cols {
                let cell = &line[Column(c)];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                let style = self.style(cell);
                let ch = if cell.flags.contains(Flags::HIDDEN) { ' ' } else { cell.c };
                let wide = cell.flags.contains(Flags::WIDE_CHAR);
                // A blank of the default style joins the text before it (a
                // line is one run, not one a word); elsewhere it is nothing.
                let blank = ch == ' ' && style == Style::default();
                if blank && !runs.last().is_some_and(|last| !sealed && last.style == style && last.col + last.cells == c as u16) {
                    continue;
                }
                match runs.last_mut() {
                    Some(last) if !wide && !sealed && last.style == style && last.col + last.cells == c as u16 => {
                        last.text.push(ch);
                        last.cells += 1;
                    }
                    _ => runs.push(Run { col: c as u16, cells: if wide { 2 } else { 1 }, text: ch.to_string(), style }),
                }
                sealed = wide;
                if let Some(zw) = cell.zerowidth() {
                    runs.last_mut().expect("pushed").text.extend(zw);
                }
            }
            // The blanks a run ended with are not drawn, when a blank of its
            // style shows nothing: a bar of a background, inverse, underline
            // or strike (a status line, nano's title) is drawn to its end.
            for r in runs.iter_mut().filter(|r| r.style.bg == Color::Default && !(r.style.inverse || r.style.underline || r.style.strike)) {
                let text = r.text.trim_end_matches(' ');
                r.cells -= (r.text.len() - text.len()) as u16;
                r.text.truncate(text.len());
            }
            rows.push(Row { runs });
        }
        let style = self.term.cursor_style();
        let point = grid.cursor.point;
        let shown = self.term.mode().contains(TermMode::SHOW_CURSOR) && style.shape != Shape::Hidden;
        let row = point.line.0 + offset as i32;
        let cursor = (shown && row >= 0 && (row as usize) < grid.screen_lines()).then(|| Cursor {
            row: row as u16,
            col: point.column.0 as u16,
            shape: match style.shape {
                Shape::Block | Shape::HollowBlock => CursorShape::Block,
                Shape::Underline => CursorShape::Underline,
                _ => CursorShape::Beam,
            },
            blinking: style.blinking,
            wide: grid[point].flags.contains(Flags::WIDE_CHAR),
        });
        View { cols: cols as u16, rows, cursor, history: grid.history_size(), offset }
    }

    fn modes(&self) -> Modes {
        let m = *self.term.mode();
        let mouse = if m.contains(TermMode::MOUSE_MOTION) {
            Mouse::Motion
        } else if m.contains(TermMode::MOUSE_DRAG) {
            Mouse::Drag
        } else if m.contains(TermMode::MOUSE_REPORT_CLICK) {
            Mouse::Click
        } else {
            Mouse::None
        };
        Modes {
            app_cursor: m.contains(TermMode::APP_CURSOR),
            app_keypad: m.contains(TermMode::APP_KEYPAD),
            alt_screen: m.contains(TermMode::ALT_SCREEN),
            bracketed_paste: m.contains(TermMode::BRACKETED_PASTE),
            mouse,
            sgr_mouse: m.contains(TermMode::SGR_MOUSE),
            alternate_scroll: m.contains(TermMode::ALTERNATE_SCROLL),
            focus_events: m.contains(TermMode::FOCUS_IN_OUT),
        }
    }

    fn history(&self) -> usize {
        self.term.grid().history_size()
    }

    fn scroll_to(&mut self, offset: usize) {
        let now = self.term.grid().display_offset() as i32;
        let want = offset.min(self.term.grid().history_size()) as i32;
        if want != now {
            self.term.scroll_display(Scroll::Delta(want - now));
        }
    }

    fn text(&self, from: Spot, to: Spot) -> String {
        let (a, b) = if from <= to { (from, to) } else { (to, from) };
        self.term.bounds_to_string(self.point(a), self.point(b))
    }

    fn word(&self, at: Spot) -> (Spot, Spot) {
        let p = self.point(at);
        let spot = |p: Point| Spot { line: p.line.0, col: p.column.0 as u16 };
        (spot(self.term.semantic_search_left(p)), spot(self.term.semantic_search_right(p)))
    }

    fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.events.told().replies)
    }

    fn title(&self) -> Option<String> {
        self.events.told().title.clone()
    }
}

struct Size {
    cols: usize,
    rows: usize,
}

impl Size {
    fn new(cols: u16, rows: u16) -> Self {
        Self { cols: cols.max(2) as usize, rows: rows.max(1) as usize }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// What the terminal tells its owner: the title and the answers it owes.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Told>>);

impl Events {
    fn told(&self) -> std::sync::MutexGuard<'_, Told> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Default)]
struct Told {
    title: Option<String>,
    replies: Vec<u8>,
}

/// Answers a program may be owed between two reads of the PTY: a reader
/// takes them after every chunk, so only a program that floods queries
/// faster than that reaches it, and its extra answers are dropped rather
/// than grown without end.
const REPLIES: usize = 64 * 1024;

impl EventListener for Events {
    fn send_event(&self, event: Event) {
        let mut told = self.told();
        match event {
            Event::Title(title) => told.title = Some(title),
            Event::ResetTitle => told.title = None,
            Event::PtyWrite(text) if told.replies.len() < REPLIES => told.replies.extend_from_slice(text.as_bytes()),
            _ => {}
        }
    }
}

/// Synchronized updates (`CSI ? 2026 h`) are applied at once: the view is
/// taken when the window draws, which is already after the bytes of a
/// read, so holding them back would only delay the frame.
#[derive(Default)]
struct NoSync;

impl Timeout for NoSync {
    fn set_timeout(&mut self, _: Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(cols: u16, rows: u16, bytes: &[u8]) -> Alacritty {
        let mut s = Alacritty::new(cols, rows);
        s.feed(bytes);
        s
    }

    fn texts(s: &Alacritty) -> Vec<String> {
        s.view().rows.iter().map(Row::text).collect()
    }

    #[test]
    fn colours_256_and_truecolor_come_as_set() {
        let s = screen(40, 3, b"plain \x1b[31mred\x1b[0m \x1b[1;38;5;208morange\x1b[0m \x1b[48;2;10;20;30mrgb\x1b[0m");
        let runs = &s.view().rows[0].runs;
        let by = |t: &str| runs.iter().find(|r| r.text == t).unwrap_or_else(|| panic!("{t:?} in {runs:?}")).style;
        assert_eq!(by("plain").fg, Color::Default);
        assert_eq!(by("red").fg, Color::Index(1));
        let orange = by("orange");
        assert_eq!((orange.fg, orange.bold), (Color::Index(208), true));
        assert_eq!(by("rgb").bg, Color::Rgb(10, 20, 30));
        assert_eq!(runs.iter().map(|r| (r.col, r.text.as_str())).collect::<Vec<_>>(), [(0, "plain"), (6, "red"), (10, "orange"), (17, "rgb")], "blanks between styles are not drawn");
        let s = screen(40, 1, b"cargo test --release   ");
        assert_eq!(s.view().rows[0].runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["cargo test --release"], "one run a line, its end trimmed");
    }

    /// Blanks that show (a background, inverse) keep the bar they draw to
    /// its end; only blanks that show nothing are trimmed off a run.
    #[test]
    fn blanks_that_show_are_kept_at_the_end_of_a_run() {
        let cells = |s: &Alacritty, pick: fn(&Style) -> bool| s.view().rows[0].runs.iter().filter(|r| pick(&r.style)).map(|r| r.cells).sum::<u16>();
        assert_eq!(cells(&screen(20, 1, b"\x1b[44m     \x1b[0m"), |st| st.bg != Color::Default), 5, "a bar of blue blanks");
        assert_eq!(cells(&screen(20, 1, b"\x1b[7m nano   \x1b[0m"), |st| st.inverse), 8, "an inverse title bar");
        assert_eq!(cells(&screen(20, 1, b"\x1b[4mab  \x1b[0m"), |st| st.underline), 4, "an underline");
        assert_eq!(cells(&screen(20, 1, b"\x1b[31mab  \x1b[0m"), |st| st.fg == Color::Index(1)), 2, "red blanks show nothing");
    }

    #[test]
    fn a_colour_the_programs_redefine_is_theirs() {
        let s = screen(10, 2, b"\x1b]4;1;rgb:ff/80/00\x07\x1b[31mx");
        assert_eq!(s.view().rows[0].runs[0].style.fg, Color::Rgb(0xff, 0x80, 0x00));
    }

    #[test]
    fn inverse_dim_underline_and_italic_are_kept() {
        let s = screen(20, 1, b"\x1b[7ma\x1b[0;2mb\x1b[0;4mc\x1b[0;3md");
        let st: Vec<Style> = s.view().rows[0].runs.iter().map(|r| r.style).collect();
        assert!(st[0].inverse && st[1].dim && st[2].underline && st[3].italic);
    }

    #[test]
    fn the_alternate_screen_comes_and_goes_with_the_history_kept() {
        let mut s = screen(20, 3, b"one\r\ntwo\r\nthree\r\nfour");
        assert_eq!(texts(&s), ["two", "three", "four"]);
        assert_eq!(s.view().history, 1);
        s.feed(b"\x1b[?1049h\x1b[H\x1b[2Jvim");
        assert!(s.modes().alt_screen);
        assert_eq!(texts(&s), ["vim", "", ""]);
        s.feed(b"\x1b[?1049l");
        assert!(!s.modes().alt_screen);
        assert_eq!(texts(&s), ["two", "three", "four"], "the shell's screen is back");
    }

    #[test]
    fn long_lines_wrap_and_rewrap_on_resize() {
        let mut s = screen(10, 4, b"0123456789abcdef");
        assert_eq!(texts(&s)[..2], ["0123456789", "abcdef"]);
        let (a, b) = (Spot { line: 0, col: 0 }, Spot { line: 1, col: 5 });
        assert_eq!(s.text(a, b), "0123456789abcdef", "a wrapped line copies as one");
        s.resize(20, 4);
        assert_eq!(s.size(), (20, 4));
        assert_eq!(texts(&s)[0], "0123456789abcdef");
    }

    #[test]
    fn wide_characters_take_two_cells_in_runs_of_their_own() {
        let s = screen(20, 2, "a漢字b👍".as_bytes());
        let runs = &s.view().rows[0].runs;
        let cells: Vec<(u16, u16, &str)> = runs.iter().map(|r| (r.col, r.cells, r.text.as_str())).collect();
        assert_eq!(cells, [(0, 1, "a"), (1, 2, "漢"), (3, 2, "字"), (5, 1, "b"), (6, 2, "👍")]);
        assert_eq!(s.view().cursor.map(|c| c.col), Some(8));
    }

    #[test]
    fn combining_marks_stay_with_their_letter() {
        let s = screen(10, 1, "e\u{301}x".as_bytes());
        assert_eq!(s.view().rows[0].runs[0].text, "e\u{301}x");
    }

    #[test]
    fn modes_follow_the_programs() {
        let s = screen(10, 2, b"\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?1004h");
        let m = s.modes();
        assert!(m.app_cursor && m.bracketed_paste && m.sgr_mouse && m.focus_events);
        assert_eq!(m.mouse, Mouse::Drag);
        let s = screen(10, 2, b"\x1b[?25l");
        assert_eq!(s.view().cursor, None, "a hidden cursor is not drawn");
    }

    #[test]
    fn the_view_scrolls_through_the_history() {
        let lines: Vec<u8> = (0..10).flat_map(|i| format!("line {i}\r\n").into_bytes()).collect();
        let mut s = screen(10, 3, &lines);
        assert_eq!(texts(&s), ["line 8", "line 9", ""]);
        s.scroll_to(4);
        let v = s.view();
        assert_eq!((v.offset, v.history), (4, 8));
        assert_eq!(texts(&s), ["line 4", "line 5", "line 6"]);
        assert_eq!(v.cursor, None, "the cursor is below the view");
        s.scroll_to(100);
        assert_eq!(s.view().offset, 8, "no further than the history");
        assert_eq!(s.text(Spot { line: -8, col: 0 }, Spot { line: -7, col: 9 }), "line 0\nline 1");
        s.scroll_to(0);
        assert_eq!(texts(&s)[1], "line 9");
    }

    #[test]
    fn a_double_click_picks_a_word() {
        let s = screen(30, 1, b"cargo test --release");
        let (a, b) = s.word(Spot { line: 0, col: 7 });
        assert_eq!(s.text(a, b), "test");
    }

    #[test]
    fn answers_and_the_title_are_given_once() {
        let mut s = screen(20, 4, b"\x1b]2;htop\x07\x1b[6n\x1b[c");
        assert_eq!(s.title().as_deref(), Some("htop"));
        let replies = s.take_replies();
        assert!(replies.starts_with(b"\x1b[1;1R"), "{replies:?}");
        assert!(s.take_replies().is_empty());
    }

    #[test]
    fn the_cursor_has_the_shape_the_programs_ask_for() {
        let s = screen(10, 2, b"ab");
        let c = s.view().cursor.expect("shown");
        assert_eq!((c.row, c.col, c.shape, c.blinking), (0, 2, CursorShape::Beam, true), "NovaOS's own: a blinking beam");
        let s = screen(10, 2, b"\x1b[2 q");
        assert_eq!(s.view().cursor.map(|c| (c.shape, c.blinking)), Some((CursorShape::Block, false)));
    }
}
