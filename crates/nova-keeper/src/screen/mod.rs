// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keeper's own copy of the terminal: a VT state fed with every byte the
//! programs write, so that a terminal attached after a restart can be drawn
//! as it was ([`redraw`]) and the agent can read the screen ([`text`]).
//! Nothing here is on the way to foot: the bytes reach it before they get
//! here.

mod redraw;
mod text;

use alacritty_terminal::{
    event::{Event, EventListener},
    grid::Dimensions,
    term::{Config, Term},
    vte::ansi::{CursorShape, CursorStyle, Processor, Timeout},
};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// Lines of history kept above the screen and drawn again on attach.
pub const HISTORY: usize = 10_000;

/// foot's cursor (`session/foot.ini`): a style the programs did not set is
/// not drawn again.
const CURSOR: CursorStyle = CursorStyle { shape: CursorShape::Beam, blinking: true };

pub struct Screen {
    term: Term<Events>,
    parser: Processor<NoSync>,
    events: Events,
}

impl Screen {
    pub fn new(cols: u16, rows: u16) -> Self {
        let config = Config { scrolling_history: HISTORY, default_cursor_style: CURSOR, kitty_keyboard: true, ..Config::default() };
        let events = Events::default();
        let term = Term::new(config, &Size::new(cols, rows), events.clone());
        Self { term, parser: Processor::new(), events }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    /// Bytes were lost before the next ones: start parsing afresh (a cut
    /// escape sequence must not swallow them) with the default pen.
    pub fn recover(&mut self) {
        self.parser = Processor::new();
        self.feed(b"\x1b[0m");
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let size = Size::new(cols, rows);
        if (size.cols, size.rows) != (self.term.columns(), self.term.screen_lines()) {
            self.term.resize(size);
        }
    }

    #[cfg(test)]
    pub fn size(&self) -> (u16, u16) {
        (self.term.columns() as u16, self.term.screen_lines() as u16)
    }

    /// Answers the programs asked of the terminal (cursor position, device
    /// attributes) since the last call. foot answers while it is attached;
    /// these are for the time nobody shows the session.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.events.0.borrow_mut().replies)
    }

    pub fn title(&self) -> String {
        self.events.0.borrow().title.clone().unwrap_or_default()
    }

    /// Bytes that draw this screen, its history, modes and title in a new
    /// terminal of the same size.
    pub fn redraw(&mut self) -> Vec<u8> {
        let title = self.title();
        redraw::redraw(&mut self.term, &title, CURSOR)
    }

    /// The text of the screen and `history` lines above it.
    pub fn text(&self, history: usize) -> String {
        text::text(self.term.grid(), history)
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
struct Events(Rc<RefCell<Told>>);

#[derive(Default)]
struct Told {
    title: Option<String>,
    replies: Vec<u8>,
}

impl EventListener for Events {
    fn send_event(&self, event: Event) {
        let mut told = self.0.borrow_mut();
        match event {
            Event::Title(title) => told.title = Some(title),
            Event::ResetTitle => told.title = None,
            // Bounded: a program that floods queries while nobody reads
            // the answers does not grow the keeper.
            Event::PtyWrite(text) if told.replies.len() < 4096 => told.replies.extend_from_slice(text.as_bytes()),
            _ => {}
        }
    }
}

/// Synchronized updates (`CSI ? 2026 h`) matter to a renderer; the keeper
/// draws nothing, so it applies every byte at once.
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

    #[test]
    fn titles_and_answers_are_kept() {
        let mut s = Screen::new(20, 4);
        s.feed(b"\x1b]2;build\x07\x1b[6n");
        assert_eq!(s.title(), "build");
        assert_eq!(s.take_replies(), b"\x1b[1;1R");
        assert!(s.take_replies().is_empty(), "each answer is given once");
    }

    #[test]
    fn synchronized_output_applies_at_once() {
        let mut s = Screen::new(20, 4);
        s.feed(b"\x1b[?2026hframe");
        assert_eq!(s.text(0), "frame", "no end of the update needed");
    }

    #[test]
    fn resize_reflows() {
        let mut s = Screen::new(10, 4);
        s.feed(b"0123456789abcdef");
        s.resize(20, 4);
        assert_eq!(s.size(), (20, 4));
        assert_eq!(s.text(0), "0123456789abcdef");
    }
}

#[cfg(test)]
mod bench {
    #[test]
    #[ignore]
    fn parse_speed() {
        let line: Vec<u8> = (0..200_000u32).flat_map(|i| format!("{i:>8} \x1b[32mlorem ipsum dolor sit amet\x1b[0m consectetur adipiscing elit sed do\r\n").into_bytes()).collect();
        let mut s = super::Screen::new(160, 50);
        let t = std::time::Instant::now();
        let mut n = 0;
        while n < 210 << 20 {
            for c in line.chunks(65536) { s.feed(c); }
            n += line.len();
        }
        let secs = t.elapsed().as_secs_f64();
        eprintln!("{} MB in {secs:.2}s = {:.0} MB/s", n >> 20, (n >> 20) as f64 / secs);
    }
}
