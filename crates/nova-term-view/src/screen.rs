// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The contract of a terminal's screen: what the programs' bytes made of
//! it, as an app draws it. A [`Screen`] is fed bytes and gives back the
//! rows on view as styled runs, the cursor, the modes the programs asked
//! for (what keys and the mouse must send), its history and the text
//! between two spots. The emulator behind it is an adapter
//! ([`crate::alacritty`]); another one is another implementation.

/// A colour as the programs set it; the app's palette decides what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    /// The terminal's own foreground or background.
    Default,
    /// One of the 256: 0–15 the palette's own, then the 6×6×6 cube and the greys.
    Index(u8),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub italic: bool,
    pub dim: bool,
    pub underline: bool,
    pub strike: bool,
    /// Foreground and background swapped (SGR 7).
    pub inverse: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self { fg: Color::Default, bg: Color::Default, bold: false, italic: false, dim: false, underline: false, strike: false, inverse: false }
    }
}

/// Text of one style from column `col`, `cells` wide. A wide character
/// (CJK, most emoji) is a run of its own two cells wide, so a font whose
/// glyph is not exactly two cells still lands on the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub col: u16,
    pub cells: u16,
    pub text: String,
    pub style: Style,
}

/// A row on view, its runs left to right; blank cells of the default
/// style between them are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub runs: Vec<Run>,
}

impl Row {
    /// The row's text with its blanks, for tests and the accessibility tree.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut at = 0u16;
        for r in &self.runs {
            while at < r.col {
                out.push(' ');
                at += 1;
            }
            out.push_str(&r.text);
            at = r.col + r.cells;
        }
        out.trim_end().to_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Beam,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub row: u16,
    pub col: u16,
    pub shape: CursorShape,
    pub blinking: bool,
    /// On a wide character: two cells.
    pub wide: bool,
}

/// What is on view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    pub cols: u16,
    pub rows: Vec<Row>,
    /// None while the programs hide it or the view is scrolled up past it.
    pub cursor: Option<Cursor>,
    /// Lines of history above the screen, and how many of them the view is
    /// scrolled up by (0: at the bottom).
    pub history: usize,
    pub offset: usize,
}

/// Which mouse events the programs asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mouse {
    #[default]
    None,
    /// Presses and releases (1000).
    Click,
    /// And motion while a button is held (1002).
    Drag,
    /// And any motion (1003).
    Motion,
}

/// What the programs asked of the terminal that changes what input sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modes {
    /// Arrows send `ESC O A` (DECCKM).
    pub app_cursor: bool,
    pub app_keypad: bool,
    /// The alternate screen (vim, htop): no history to scroll.
    pub alt_screen: bool,
    /// Pastes come between `ESC [200~` and `ESC [201~`.
    pub bracketed_paste: bool,
    pub mouse: Mouse,
    /// Mouse reports in SGR form (1006).
    pub sgr_mouse: bool,
    /// The wheel on the alternate screen sends arrows (1007).
    pub alternate_scroll: bool,
    /// The program hears focus in and out (1004).
    pub focus_events: bool,
}

/// A cell in the screen's lines: `line` 0 is the top of the screen,
/// negative lines are history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub line: i32,
    pub col: u16,
}

/// A terminal's screen. Implementations are `Send`: the bytes are parsed
/// on a reader thread, the view is taken on the window's.
pub trait Screen: Send {
    /// What the programs wrote.
    fn feed(&mut self, bytes: &[u8]);
    /// The terminal is `cols`×`rows` now (lines rewrap).
    fn resize(&mut self, cols: u16, rows: u16);
    fn size(&self) -> (u16, u16);
    fn view(&self) -> View;
    fn modes(&self) -> Modes;
    /// Lines of history above the screen.
    fn history(&self) -> usize;
    /// Scroll the view up by `offset` lines of history (0: the bottom).
    fn scroll_to(&mut self, offset: usize);
    /// The text from `from` to `to`, both included; wrapped lines are
    /// joined, others end in a newline.
    fn text(&self, from: Spot, to: Spot) -> String;
    /// The word around `at`, as a double click picks it.
    fn word(&self, at: Spot) -> (Spot, Spot);
    /// Answers the programs asked of the terminal (cursor position, device
    /// attributes) since the last call: they go back into the PTY.
    fn take_replies(&mut self) -> Vec<u8>;
    /// The window title the programs set last.
    fn title(&self) -> Option<String>;
}
