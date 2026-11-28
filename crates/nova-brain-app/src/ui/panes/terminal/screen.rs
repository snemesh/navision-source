// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screen of a tab as primitives: each run of one style is a
//! monospace text at its column, with its background, underline and
//! strike as plates under and over it; the selection and the cursor on
//! top. Colours the programs name come from the terminal palette of the
//! tokens (`color.terminal.ansi`, foot's), the 256 and truecolor as they
//! are. The view scrolls between lines: rows are drawn `shift` higher.

use super::super::super::B;
use nova_anim::RectF;
use nova_brain::terminal::{Geometry, Mark};
use nova_paint::PlateStyle;
use nova_term_view::{Color as TermColor, CursorShape, Run, Style, View};
use nova_theme::Color;

/// The screen's text: the mockup's 12 px on 19 px lines.
pub(super) const SIZE: f32 = 12.0;
pub(super) const LINE: f32 = 19.0;

/// The colours a screen is drawn in.
pub(super) struct Palette<'a> {
    pub ansi: &'a [Color; 16],
    pub fg: Color,
    pub bg: Color,
    pub cursor: Color,
    pub selection: Color,
}

impl Palette<'_> {
    pub fn color(&self, c: TermColor, default: Color) -> Color {
        match c {
            TermColor::Default => default,
            TermColor::Index(i) if i < 16 => self.ansi[i as usize],
            TermColor::Index(i) => {
                let [r, g, b] = xterm256(i);
                rgb(r, g, b)
            }
            TermColor::Rgb(r, g, b) => rgb(r, g, b),
        }
    }

    /// The text's and the background's colour of `style` (`None`: the
    /// screen's own, nothing to draw under the text).
    fn colors(&self, style: &Style) -> (Color, Option<Color>) {
        let (mut fg, mut bg) = (style.fg, style.bg);
        if style.inverse {
            std::mem::swap(&mut fg, &mut bg);
        }
        let swapped = style.inverse;
        let fg = self.color(fg, if swapped { self.bg } else { self.fg });
        let bg = (bg != TermColor::Default || swapped).then(|| self.color(bg, if swapped { self.fg } else { self.bg }));
        (if style.dim { fg.with_alpha(fg.a * 0.6) } else { fg }, bg)
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

/// Colours 16–255 of xterm: a 6×6×6 cube, then 24 greys.
fn xterm256(i: u8) -> [u8; 3] {
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match i {
        16..=231 => {
            let n = i - 16;
            [STEPS[(n / 36) as usize], STEPS[(n / 6 % 6) as usize], STEPS[(n % 6) as usize]]
        }
        232..=255 => [8 + 10 * (i - 232); 3],
        _ => [0, 0, 0],
    }
}

/// Draw `view` in `g`'s screen: `selection` lit, the cursor when `cursor`.
pub(super) fn draw(b: &mut B, view: &View, g: &Geometry, pal: &Palette, selection: Option<(Mark, Mark)>, cursor: bool) {
    let area = RectF::new(g.x, g.y, g.w, g.h);
    b.clip(Some(area));
    let top = g.y - g.shift;
    for (row, line) in view.rows.iter().enumerate() {
        let y = top + row as f32 * g.line;
        for run in &line.runs {
            background(b, run, g, y, pal);
        }
    }
    if let Some((from, to)) = selection {
        lit(b, view, g, top, from.min(to), from.max(to), pal.selection);
    }
    for (row, line) in view.rows.iter().enumerate() {
        let y = top + row as f32 * g.line;
        for run in &line.runs {
            text(b, run, g, y, pal);
        }
    }
    if let Some(c) = view.cursor.filter(|_| cursor) {
        let x = g.x + c.col as f32 * g.cell;
        let y = top + c.row as f32 * g.line;
        let w = g.cell * if c.wide { 2.0 } else { 1.0 };
        let r = match c.shape {
            CursorShape::Beam => RectF::new(x, y + 1.0, 2.0, g.line - 2.0),
            CursorShape::Underline => RectF::new(x, y + g.line - 2.0, w, 2.0),
            CursorShape::Block => RectF::new(x, y, w, g.line),
        };
        b.plate("term-cursor", r, PlateStyle::fill(0.0, pal.cursor, pal.cursor));
        // The letter under a block shows through it in the screen's colour.
        if c.shape == CursorShape::Block {
            let under = view.rows.get(c.row as usize).and_then(|l| l.runs.iter().find(|r| r.col <= c.col && c.col < r.col + r.cells));
            if let Some(cell) = under.and_then(|r| cell(&r.text, (c.col - r.col) as usize)).filter(|t| !t.trim().is_empty()) {
                let st = b.mono(SIZE, pal.bg);
                b.line(x, y, g.line, cell, st);
            }
        }
    }
    b.clip(None);
}

/// The `n`-th cell's text of a run: a letter with the combining marks
/// after it (a run's wide letters are runs of their own).
fn cell(text: &str, n: usize) -> Option<String> {
    let mut cells = Vec::new();
    for ch in text.chars() {
        match cells.last_mut() {
            Some(last) if is_mark(ch) => String::push(last, ch),
            _ => cells.push(ch.to_string()),
        }
    }
    cells.into_iter().nth(n)
}

/// A combining mark (it takes no cell of its own).
fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F | 0x200D | 0xFE0F)
}

fn background(b: &mut B, run: &Run, g: &Geometry, y: f32, pal: &Palette) {
    if let (_, Some(bg)) = pal.colors(&run.style) {
        let r = RectF::new(g.x + run.col as f32 * g.cell, y, run.cells as f32 * g.cell, g.line);
        b.plate("term-bg", r, PlateStyle::fill(0.0, bg, bg));
    }
}

fn text(b: &mut B, run: &Run, g: &Geometry, y: f32, pal: &Palette) {
    let (fg, _) = pal.colors(&run.style);
    let x = g.x + run.col as f32 * g.cell;
    let w = run.cells as f32 * g.cell;
    if !run.text.trim().is_empty() {
        let mut st = b.mono(SIZE, fg);
        st.weight = if run.style.bold { 700 } else { 400 };
        st.italic = run.style.italic;
        b.line(x, y, g.line, run.text.clone(), st);
    }
    if run.style.underline {
        b.plate("term-under", RectF::new(x, y + g.line - 3.0, w, 1.0), PlateStyle::fill(0.0, fg, fg));
    }
    if run.style.strike {
        b.plate("term-strike", RectF::new(x, y + g.line / 2.0, w, 1.0), PlateStyle::fill(0.0, fg, fg));
    }
}

/// Light the cells from `from` to `to` (in the history's lines), as a
/// terminal does: whole lines between, to the end of the first and from
/// the start of the last.
fn lit(b: &mut B, view: &View, g: &Geometry, top: f32, from: Mark, to: Mark, color: Color) {
    let first = view.history as i64 - g.offset as i64;
    for row in 0..view.rows.len() {
        let line = first + row as i64;
        if line < from.line || line > to.line {
            continue;
        }
        let start = if line == from.line { from.col } else { 0 };
        let end = if line == to.line { to.col + 1 } else { view.cols };
        if end > start {
            let r = RectF::new(g.x + start as f32 * g.cell, top + row as f32 * g.line, (end - start) as f32 * g.cell, g.line);
            b.plate("term-sel", r, PlateStyle::fill(0.0, color, color));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_keeps_its_combining_marks() {
        assert_eq!(cell("ae\u{301}x", 1).as_deref(), Some("e\u{301}"));
        assert_eq!(cell("ae\u{301}x", 2).as_deref(), Some("x"), "the mark takes no cell");
        assert_eq!(cell("ab", 5), None);
    }

    #[test]
    fn the_256_colours_are_xterms() {
        assert_eq!(xterm256(16), [0, 0, 0]);
        assert_eq!(xterm256(196), [255, 0, 0]);
        assert_eq!(xterm256(208), [255, 135, 0]);
        assert_eq!(xterm256(231), [255, 255, 255]);
        assert_eq!(xterm256(232), [8, 8, 8]);
        assert_eq!(xterm256(255), [238, 238, 238]);
    }

    #[test]
    fn inverse_swaps_and_the_default_background_is_not_drawn() {
        let ansi = [Color::hex(0x111111); 16];
        let pal = Palette { ansi: &ansi, fg: Color::hex(0xEEEEEE), bg: Color::hex(0x222222), cursor: Color::WHITE, selection: Color::WHITE };
        assert_eq!(pal.colors(&Style::default()), (Color::hex(0xEEEEEE), None));
        let inv = Style { inverse: true, ..Style::default() };
        assert_eq!(pal.colors(&inv), (Color::hex(0x222222), Some(Color::hex(0xEEEEEE))), "less's status line");
        let red = Style { fg: TermColor::Index(1), bg: TermColor::Rgb(0, 0, 255), ..Style::default() };
        assert_eq!(pal.colors(&red), (Color::hex(0x111111), Some(Color::hex(0x0000FF))));
    }
}
