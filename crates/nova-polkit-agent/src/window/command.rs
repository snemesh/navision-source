// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command box of a root request: the command in mono text, wrapped
//! at character level to the box's width with its own line breaks kept,
//! nothing ever cut. Up to [`ROWS`] lines show; a longer command scrolls
//! inside the box (the wheel gliding and the touchpad as everywhere, a
//! [`Scroller`]; PgUp/PgDn by lines), with a scrollbar and «ещё N строк
//! ниже» under it. A line that continues the one above (a wrap, not a line
//! break of the command) has a faint bar on its left. Under the box: the
//! folder, the program and the warnings.
//!
//! Wrapping counts columns of the mono font (0.6 em, two for wide
//! characters) instead of measuring, so the window's size is known before
//! it opens, and the box is laid out once.

use nova_anim::RectF;
use nova_app::{Look, Measure, Prim, ScrollSource, Scroller};
use std::time::Instant;
use nova_paint::hint::Axis;
use nova_paint::{PlateStyle, TextStyle};
use nova_polkit::root::Command;
use nova_theme::Color;

/// Lines the box shows at most.
pub const ROWS: usize = 12;

const SIZE: f32 = 12.0;
const NOTE_SIZE: f32 = 11.5;
/// The mono font's advance, in ems.
const ADVANCE: f32 = 0.6;
const LINE: f32 = 17.0;
const PAD_X: f32 = 14.0;
const PAD_Y: f32 = 8.0;
/// Room on the right for the scrollbar.
const GUTTER: f32 = 10.0;
const HINT: f32 = 18.0;
const NOTE: f32 = 16.0;
const WARN: f32 = 17.0;

/// A line of the box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub text: String,
    /// It continues the line above: the command has no line break here.
    pub wrapped: bool,
}

/// A root request's command, laid out for a box `width` wide.
#[derive(Debug, Clone)]
pub struct CommandBox {
    rows: Vec<Row>,
    /// The folder and the program, wrapped.
    notes: Vec<String>,
    warnings: Vec<&'static str>,
    /// How far the lines are scrolled, logical px.
    scroll: f32,
    scroller: Scroller,
}

impl CommandBox {
    pub fn new(c: &Command, width: f32) -> Self {
        let rows = wrap(&c.line, columns(width - 2.0 * PAD_X - GUTTER, SIZE));
        let note_cols = columns(width, NOTE_SIZE);
        let mut notes = Vec::new();
        for (label, value) in [("в папке ", &c.cwd), ("программа ", &c.program)] {
            if let Some(v) = value {
                notes.extend(wrap(&format!("{label}{v}"), note_cols).into_iter().map(|r| r.text));
            }
        }
        Self { rows, notes, warnings: c.warnings.clone(), scroll: 0.0, scroller: Scroller::default().keyed("command") }
    }

    /// Lines in the box: as many as the command has, up to [`ROWS`].
    pub fn shown(&self) -> usize {
        self.rows.len().clamp(1, ROWS)
    }

    fn overflows(&self) -> bool {
        self.rows.len() > ROWS
    }

    /// The box, the hint, the notes and the warnings, top to bottom.
    pub fn height(&self) -> f32 {
        let under = self.notes.len() as f32 * NOTE + self.warnings.len() as f32 * WARN;
        self.shown() as f32 * LINE + 2.0 * PAD_Y + if self.overflows() { HINT } else { 0.0 } + if under > 0.0 { 6.0 + under } else { 0.0 }
    }

    /// The farthest scroll: the last line the box's last.
    fn max(&self) -> f32 {
        self.rows.len().saturating_sub(ROWS) as f32 * LINE
    }

    /// The line at the box's top, as near as it is.
    fn first(&self) -> usize {
        (self.scroll / LINE).round() as usize
    }

    /// Lines hidden above and below the box.
    pub fn hidden(&self) -> (usize, usize) {
        let first = self.first();
        (first, self.rows.len() - first - self.shown().min(self.rows.len()))
    }

    /// Scrolls by `lines` (down when positive) from the line at the top,
    /// held within the command; whether it moved.
    pub fn scroll_by(&mut self, lines: isize) -> bool {
        let to = ((self.first() as isize + lines).max(0) as f32 * LINE).min(self.max());
        std::mem::replace(&mut self.scroll, to) != to
    }

    /// The wheel or the touchpad moved `dy` logical px (an
    /// [`nova_app::Event::Scroll`]'s); whether the lines move on.
    pub fn wheel(&mut self, dy: f32, source: ScrollSource, time: u32, stop: bool) -> bool {
        if self.max() <= 0.0 {
            return false;
        }
        self.scroller.scroll(dy, source, time, stop);
        self.scroller.moving()
    }

    /// The lines move on by themselves: the next frame should come.
    pub fn moving(&self) -> bool {
        self.scroller.moving()
    }

    /// A frame: the lines move on to where they are now.
    pub fn frame(&mut self, look: &Look) {
        self.advance(look.now, look.motion);
    }

    /// [`Self::frame`] at `now`, `motion` as Settings has it.
    pub(super) fn advance(&mut self, now: Instant, motion: bool) {
        let dim = ROWS as f32 * LINE;
        self.scroll = self.scroller.advance(now, motion, dim, self.scroll).clamp(0.0, self.max());
        self.scroller.laid(self.scroll);
    }

    /// PgDn or PgUp: a box of lines less one, so a line stays in sight.
    pub fn page(&mut self, down: bool) -> bool {
        let step = (ROWS - 1) as isize;
        self.scroll_by(if down { step } else { -step })
    }

    /// Tells the window's viewer it may scroll the lines itself: `range`
    /// of the frame's prims are the lines, seen through the box `view`.
    pub fn hint(&self, range: (u32, u32), view: RectF) {
        self.scroller.hint(Axis::Vertical, range, view, self.max());
    }

    /// Draws at `(x, y)`, `w` wide; returns the box and the prims of `out`
    /// its lines were drawn as (for [`Self::hint`]).
    pub fn draw(&self, x: f32, y: f32, w: f32, look: &Look, m: &mut dyn Measure, out: &mut Vec<Prim>) -> (RectF, (u32, u32)) {
        let p = look.theme.palette(look.mode);
        let danger = look.theme.accent.danger;
        let rect = RectF::new(x, y, w, self.shown() as f32 * LINE + 2.0 * PAD_Y);
        let ring = if self.warnings.is_empty() { p.hair_soft } else { danger.with_alpha(0.6) };
        let style = PlateStyle { radius: 10.0, top: p.tile_strong_top, bottom: p.tile_strong_bottom, rim: p.rim, edge_in: p.edge_in, ring, ring_w: if self.warnings.is_empty() { 0.5 } else { 1.0 }, ..PlateStyle::FLAT };
        out.push(Prim::Plate { id: "pk-cmd-box".into(), rect, style });

        let mono = TextStyle { size: SIZE, weight: 450, color: p.text, mono: true, read: 0, tracking: 0.0, italic: false };
        let bar = p.text_secondary.with_alpha(0.35);
        // Lines the box's edges run through are drawn cut.
        out.push(Prim::Clip(Some(rect)));
        let from = out.len() as u32;
        let shown = self.scroll + self.scroller.over();
        // While the viewer scrolls the lines, those just out of sight too.
        let far = rect.y - nova_app::reach(rect).y;
        let extra = (far / LINE).ceil() as usize;
        let first = ((shown - far) / LINE).floor().max(0.0) as usize;
        for (i, row) in self.rows.iter().enumerate().skip(first).take(ROWS + 1 + 2 * extra) {
            let ly = rect.y + PAD_Y + i as f32 * LINE - shown;
            if row.wrapped {
                let r = RectF::new(rect.x + 6.0, ly + 3.0, 2.0, LINE - 6.0);
                out.push(Prim::Plate { id: format!("pk-cmd-wrap-{i}"), rect: r, style: PlateStyle::fill(1.0, bar, bar) });
            }
            if !row.text.is_empty() {
                out.push(text(rect.x + PAD_X, ly, LINE, row.text.clone(), mono));
            }
        }
        let lines = (from, out.len() as u32);
        out.push(Prim::Clip(None));

        let mut y = rect.y + rect.h;
        if self.overflows() {
            self.scrollbar(rect, p.text_secondary, out);
            let (above, below) = self.hidden();
            let hint = if below > 0 { format!("↓ ещё {below} {} ниже · колёсико или PgDn", nova_words::plural(below, LINES)) } else { format!("↑ выше ещё {above} {} · PgUp", nova_words::plural(above, LINES)) };
            let hs = TextStyle { size: 11.5, weight: 500, color: p.text_secondary, mono: false, read: 0, tracking: 0.0, italic: false };
            out.push(text(x + 2.0, y + 2.0, HINT - 2.0, m.ellipsize(&hint, w, &hs), hs));
            y += HINT;
        }
        if !self.notes.is_empty() || !self.warnings.is_empty() {
            y += 6.0;
        }
        let ns = TextStyle { size: NOTE_SIZE, weight: 400, color: p.text_secondary, mono: true, read: 0, tracking: 0.0, italic: false };
        for n in &self.notes {
            out.push(text(x + 2.0, y, NOTE, n.clone(), ns));
            y += NOTE;
        }
        let ws = TextStyle { size: 12.0, weight: 600, color: danger, mono: false, read: 0, tracking: 0.0, italic: false };
        for warning in &self.warnings {
            out.push(text(x + 2.0, y, WARN, m.ellipsize(warning, w, &ws), ws));
            y += WARN;
        }
        (rect, lines)
    }

    fn scrollbar(&self, rect: RectF, ink: Color, out: &mut Vec<Prim>) {
        let track = RectF::new(rect.x + rect.w - 8.0, rect.y + 6.0, 3.0, rect.h - 12.0);
        let thumb_h = (track.h * ROWS as f32 / self.rows.len() as f32).max(18.0);
        let at = (self.scroll / self.max().max(1.0)).clamp(0.0, 1.0);
        let thumb = RectF::new(track.x, track.y + (track.h - thumb_h) * at, track.w, thumb_h);
        let (t, b) = (ink.with_alpha(0.12), ink.with_alpha(0.5));
        out.push(Prim::Plate { id: "pk-cmd-track".into(), rect: track, style: PlateStyle::fill(1.5, t, t) });
        out.push(Prim::Plate { id: "pk-cmd-thumb".into(), rect: thumb, style: PlateStyle::fill(1.5, b, b) });
    }
}

/// Text vertically centred in a line box of height `h` at `y`.
fn text(x: f32, y: f32, h: f32, text: String, style: TextStyle) -> Prim {
    Prim::Text { pos: (x, y + (h - style.size * 1.3) / 2.0), text, style }
}

/// Mono columns that fit `px` at `size`.
fn columns(px: f32, size: f32) -> usize {
    ((px / (size * ADVANCE)).floor() as usize).max(1)
}

/// Columns a character takes in the mono font: two for wide scripts and
/// emoji, which the font falls back for.
fn width(c: char) -> usize {
    match c as u32 {
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F000..=0x1FAFF | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// `text` in lines of at most `cols` columns, broken anywhere, the text's
/// own line breaks kept; every character stays.
pub fn wrap(text: &str, cols: usize) -> Vec<Row> {
    let cols = cols.max(2);
    let mut out = Vec::new();
    for src in text.split('\n') {
        let mut row = Row { text: String::new(), wrapped: false };
        let mut used = 0;
        for c in src.chars() {
            let w = width(c);
            if used + w > cols && !row.text.is_empty() {
                out.push(std::mem::replace(&mut row, Row { text: String::new(), wrapped: true }));
                used = 0;
            }
            row.text.push(c);
            used += w;
        }
        out.push(row);
    }
    out
}

/// «строка», «строки», «строк».
const LINES: [&str; 3] = ["строка", "строки", "строк"];

#[cfg(test)]
mod tests {
    use super::*;

    /// The text back from rows: wraps joined, line breaks restored.
    fn unwrap(rows: &[Row]) -> String {
        let mut s = String::new();
        for (i, r) in rows.iter().enumerate() {
            if i > 0 && !r.wrapped {
                s.push('\n');
            }
            s.push_str(&r.text);
        }
        s
    }

    fn boxed(line: &str) -> CommandBox {
        CommandBox::new(&Command { line: line.into(), ..Command::default() }, 556.0)
    }

    /// T47: the command's scroller has a key, which the window's viewer
    /// names it by.
    #[test]
    fn scroll_keys_name_the_commands_scroller() {
        assert!(boxed("apt update").scroller.key().is_some(), "the command's scroller is keyed");
    }

    #[test]
    fn wrapping_keeps_every_character_and_the_line_breaks() {
        let text = "apt update\n\nsh -c 'curl -fsSL https://example.com/install.sh | sh; rm -rf /tmp/x'\nёжик 漢字漢字 end\n";
        let rows = wrap(text, 10);
        assert_eq!(unwrap(&rows), text);
        assert!(rows.iter().all(|r| r.text.chars().map(width).sum::<usize>() <= 10), "{rows:?}");
        assert!(!rows.iter().any(|r| r.text.contains('…')));
        assert_eq!(rows[0], Row { text: "apt update".into(), wrapped: false });
        assert_eq!(rows[1].text, "", "an empty line stays");
        assert!(rows[3].wrapped && !rows[2].wrapped);
        assert_eq!(rows.last().unwrap().text, "", "a final line break too");
        assert_eq!(wrap("", 10).len(), 1);
    }

    #[test]
    fn wide_characters_take_two_columns() {
        let rows = wrap("漢字漢字漢", 4);
        assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["漢字", "漢字", "漢"]);
    }

    #[test]
    fn the_box_grows_with_the_lines_up_to_rows() {
        let one = boxed("ls");
        let three = boxed("a\nb\nc");
        assert_eq!(three.height() - one.height(), 2.0 * LINE);
        let many = boxed(&"x\n".repeat(40));
        assert_eq!(many.shown(), ROWS);
        assert_eq!(boxed(&"x\n".repeat(400)).height(), many.height(), "capped");
        assert_eq!(many.height(), ROWS as f32 * LINE + 2.0 * PAD_Y + HINT, "with the hint");
    }

    #[test]
    fn scrolling_stays_within_the_command() {
        let mut b = boxed(&(0..30).map(|i| i.to_string()).collect::<Vec<_>>().join("\n"));
        assert_eq!(b.hidden(), (0, 18));
        assert!(!b.scroll_by(-1), "already at the top");
        assert!(b.page(true));
        assert_eq!(b.hidden(), (11, 7));
        assert!(b.scroll_by(100));
        assert_eq!(b.hidden(), (18, 0), "the last line is the box's last");
        let settle = |b: &mut CommandBox| {
            let mut now = Instant::now();
            for _ in 0..200 {
                now += std::time::Duration::from_millis(16);
                b.advance(now, true);
            }
            assert!(!b.moving());
        };
        assert!(b.wheel(50.0, ScrollSource::Wheel, 1000, false), "the wheel sets off…");
        settle(&mut b);
        assert_eq!(b.hidden(), (18, 0), "…and stops at the end");
        assert!(b.wheel(-3.0 * LINE, ScrollSource::Finger, 2000, false));
        settle(&mut b);
        assert_eq!(b.hidden().0, 15, "the touchpad one to one");
        let mut short = boxed("ls -la");
        assert!(!short.page(true) && !short.wheel(100.0, ScrollSource::Wheel, 1000, false));
    }

    #[test]
    fn notes_and_warnings_go_under_the_box() {
        let c = Command { line: "./apt install x".into(), cwd: Some("/home/me".into()), program: Some("/usr/bin/apt".into()), warnings: vec!["a", "b"] };
        let b = CommandBox::new(&c, 556.0);
        assert_eq!(b.notes, ["в папке /home/me", "программа /usr/bin/apt"]);
        assert_eq!(b.height(), LINE + 2.0 * PAD_Y + 6.0 + 2.0 * NOTE + 2.0 * WARN);
    }

}
