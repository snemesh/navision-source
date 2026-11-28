// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Selecting text in the transcript with the mouse: a drag picks letters, a
//! double click a word, a triple click a paragraph, Shift+click moves the
//! end, ⌘A takes it all; where the highlight goes and the text ⌘C copies.
//!
//! Pointer events come between frames, without widths, so a gesture waits
//! as a point and lands on the lines of the next layout, which measures
//! (`Measure`) to find the letter under the pointer. A line may mix styles
//! (bold, inline code, a link): it carries its runs and where each starts.
//!
//! ⌘C keeps the answer's shape: list items get their marks back, quotes
//! their `> `, table cells are joined by tabs (a table pastes into a
//! spreadsheet as one).

use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::TextStyle;
use std::sync::Arc;

/// A line of the transcript: the journal entry it comes from and its number
/// within that entry. It stays put while later lines arrive, and keys are
/// ordered as the lines are drawn.
pub type LineKey = (u64, u32);

/// What joins a line to the one before it in copied text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Join {
    /// A new paragraph: an empty line between.
    Para,
    /// A line break of the source.
    Break,
    /// Wrapped at a space.
    Space,
    /// Wrapped inside a word too long for the line.
    Glue,
    /// The next cell of a table row.
    Tab,
}

/// A line as drawn: where its text starts and the box it stands in,
/// from the origin its layout was given (`Selection::lay_out_at`).
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub key: LineKey,
    pub x: f32,
    pub y: f32,
    pub h: f32,
    pub text: Arc<str>,
    pub style: TextStyle,
    pub join: Join,
    /// Runs of other styles: from which byte, in what style, and where its
    /// text starts (from `x`). None: the whole line in `style`.
    pub runs: Vec<(usize, TextStyle, f32)>,
    /// What a copy puts before the line when the selection takes more than
    /// this line and starts at its beginning: a list mark, `> `.
    pub pre: String,
}

impl Line {
    /// A line of one style.
    pub fn plain(key: LineKey, (x, y, h): (f32, f32, f32), text: impl Into<Arc<str>>, style: TextStyle, join: Join) -> Self {
        Self { key, x, y, h, text: text.into(), style, join, runs: Vec::new(), pre: String::new() }
    }

    /// How far from `x` the place before byte `at` is.
    pub fn x_at(&self, at: usize, m: &mut dyn Measure) -> f32 {
        let at = at.min(self.text.len());
        match self.runs.iter().rev().find(|(start, ..)| *start <= at) {
            Some((start, style, x)) => x + m.text_width(self.text.get(*start..at).unwrap_or_default(), style),
            None => m.text_width(self.text.get(..at).unwrap_or(&self.text), &self.style),
        }
    }
}

/// A place between two letters of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub key: LineKey,
    /// Byte index into the line's text.
    pub at: usize,
}

#[derive(Debug, Default)]
pub struct Selection {
    /// The lines of the last layout, in order, shared with the layout
    /// that made them, and where their (0, 0) is in the window.
    lines: Arc<[Line]>,
    origin: (f32, f32),
    /// What those lines were laid out for (session, width): another layout
    /// moves every line, so the selection goes.
    layout: u64,
    /// Where the selection started and where it reaches, in either order.
    span: Option<(Pos, Pos)>,
    /// A press not placed yet: the point and the click count.
    press: Option<((f32, f32), u32)>,
    /// Where the pointer drags the selection's end to.
    head: Option<(f32, f32)>,
    /// The button is still down after a single press.
    held: bool,
}

impl Selection {
    /// A press over the text: 1 click starts a drag, 2 pick a word, 3 a
    /// paragraph. Whatever was selected goes.
    pub fn press(&mut self, at: (f32, f32), clicks: u32) {
        self.press = Some((at, clicks));
        self.head = None;
        self.held = clicks == 1;
        self.span = None;
    }

    /// Shift+click: the selection's end goes to `at` and follows a drag from
    /// there; with nothing selected, a plain press.
    pub fn extend_to(&mut self, at: (f32, f32)) {
        if self.span.is_none() {
            return self.press(at, 1);
        }
        self.press = None;
        self.head = Some(at);
        self.held = true;
    }

    /// ⌘A: every line of the transcript; false when it has none.
    pub fn select_all(&mut self) -> bool {
        let (Some(first), Some(last)) = (self.lines.first(), self.lines.last()) else { return false };
        self.span = Some((Pos { key: first.key, at: 0 }, Pos { key: last.key, at: last.text.len() }));
        self.press = None;
        self.head = None;
        true
    }

    /// Nothing selected any more (the draft took the keyboard).
    pub fn clear(&mut self) {
        *self = Self { lines: std::mem::take(&mut self.lines), origin: self.origin, layout: self.layout, ..Self::default() };
    }

    /// The pointer moved; true when that drags the selection (a redraw).
    pub fn drag_to(&mut self, at: (f32, f32)) -> bool {
        if self.held {
            self.head = Some(at);
        }
        self.held
    }

    pub fn release(&mut self) {
        self.held = false;
    }

    /// The lines of a new layout; gestures waiting for them land now. While
    /// the button is down the end follows the pointer again, since the text
    /// may have scrolled under it.
    pub fn lay_out(&mut self, layout: u64, lines: Vec<Line>, m: &mut dyn Measure) {
        self.lay_out_at(layout, lines.into(), (0.0, 0.0), m);
    }

    /// The same with the lines placed from `origin`: a layout kept from
    /// frame to frame gives the same lines and only moves them as it
    /// scrolls.
    pub fn lay_out_at(&mut self, layout: u64, lines: Arc<[Line]>, origin: (f32, f32), m: &mut dyn Measure) {
        if layout != self.layout {
            self.layout = layout;
            self.span = None;
        }
        self.lines = lines;
        self.origin = origin;
        if let Some((at, clicks)) = self.press.take() {
            self.span = self.place(at, m).map(|p| match clicks {
                1 => (p, p),
                2 => self.word(p),
                _ => self.paragraph(p),
            });
        }
        let head = if self.held { self.head } else { self.head.take() };
        if let (Some(at), Some((anchor, _))) = (head, self.span) {
            if let Some(p) = self.place(at, m) {
                self.span = Some((anchor, p));
            }
        }
    }

    /// The selected text, as ⌘C copies it; None when nothing is selected.
    pub fn text(&self) -> Option<String> {
        let (a, b) = self.ordered()?;
        let mut out = String::new();
        let many = a.key != b.key;
        for (i, l) in self.lines.iter().filter(|l| l.key >= a.key && l.key <= b.key).enumerate() {
            let from = if l.key == a.key { a.at } else { 0 };
            let to = if l.key == b.key { b.at } else { l.text.len() };
            if i > 0 {
                out.push_str(match l.join {
                    Join::Para => "\n\n",
                    Join::Break => "\n",
                    Join::Space => " ",
                    Join::Glue => "",
                    Join::Tab => "\t",
                });
            }
            if many && from == 0 {
                out.push_str(&l.pre);
            }
            out.push_str(l.text.get(from..to.max(from)).unwrap_or_default());
        }
        // Bullets hang behind an en space; a plain one reads better pasted.
        Some(out.replace('\u{2002}', " "))
    }

    /// Where the highlight of `line` (one of the laid-out lines) goes: under its selected letters, and a
    /// little past its end when the selection goes on to the next line.
    pub fn highlight(&self, line: &Line, m: &mut dyn Measure) -> Option<RectF> {
        let (a, b) = self.ordered()?;
        if line.key < a.key || line.key > b.key {
            return None;
        }
        let from = if line.key == a.key { a.at } else { 0 };
        let (to, more) = if line.key == b.key { (b.at, false) } else { (line.text.len(), true) };
        if from >= to && !more {
            return None;
        }
        let (ox, oy) = self.origin;
        let x0 = ox + line.x + line.x_at(from, m);
        let x1 = ox + line.x + line.x_at(to, m) + if more { 5.0 } else { 0.0 };
        Some(RectF::new(x0, oy + line.y, (x1 - x0).max(0.0), line.h))
    }

    /// The first and the last line the selection takes, in reading order;
    /// `None` when it has no letters.
    pub fn keys(&self) -> Option<(LineKey, LineKey)> {
        self.ordered().map(|(a, b)| (a.key, b.key))
    }

    /// The button is still down: the selection is being made.
    pub fn held(&self) -> bool {
        self.held
    }

    /// The selection in reading order, if it has any letters.
    fn ordered(&self) -> Option<(Pos, Pos)> {
        let (a, b) = self.span?;
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        (a != b).then_some((a, b))
    }

    /// The place nearest to a point: above the text its start, below it its
    /// end, otherwise on the nearest line, and of lines side by side (the
    /// cells of a table row) the one the point is in, by x.
    fn place(&self, (x, y): (f32, f32), m: &mut dyn Measure) -> Option<Pos> {
        let (x, y) = (x - self.origin.0, y - self.origin.1);
        let (first, last) = (self.lines.first()?, self.lines.last()?);
        if y < first.y {
            return Some(Pos { key: first.key, at: 0 });
        }
        if y >= last.y + last.h {
            return Some(Pos { key: last.key, at: last.text.len() });
        }
        let off = |l: &Line| if y < l.y { l.y - y } else { (y - l.y - l.h).max(0.0) };
        let near = self.lines.iter().map(off).min_by(f32::total_cmp)?;
        let row: Vec<&Line> = self.lines.iter().filter(|l| off(l) <= near + 0.01).collect();
        let line = row.iter().rev().find(|l| l.x <= x).or(row.first())?;
        Some(Pos { key: line.key, at: letter_at(line, x - line.x, m) })
    }

    fn line(&self, key: LineKey) -> Option<&Line> {
        self.lines.iter().find(|l| l.key == key)
    }

    /// The word around `p` ([`nova_edit::word_at`]: a path or a command
    /// whole, without the full stop or colon after it).
    fn word(&self, p: Pos) -> (Pos, Pos) {
        let Some(line) = self.line(p.key) else { return (p, p) };
        let r = nova_edit::word_at(&line.text, p.at);
        (Pos { key: p.key, at: r.start }, Pos { key: p.key, at: r.end })
    }

    /// The whole paragraph `p` is in: its wrapped lines together.
    fn paragraph(&self, p: Pos) -> (Pos, Pos) {
        let Some(i) = self.lines.iter().position(|l| l.key == p.key) else { return (p, p) };
        let wraps = |l: &Line| matches!(l.join, Join::Space | Join::Glue);
        let mut first = i;
        while first > 0 && wraps(&self.lines[first]) {
            first -= 1;
        }
        let mut last = i;
        while last + 1 < self.lines.len() && wraps(&self.lines[last + 1]) {
            last += 1;
        }
        let end = &self.lines[last];
        (Pos { key: self.lines[first].key, at: 0 }, Pos { key: end.key, at: end.text.len() })
    }
}

/// The place between letters of `line` nearest to `dx` from its start.
fn letter_at(line: &Line, dx: f32, m: &mut dyn Measure) -> usize {
    let text = &line.text;
    if dx <= 0.0 || text.is_empty() {
        return 0;
    }
    // Between letters as a reader sees them: never inside 👍🏽.
    let bounds: Vec<usize> = nova_edit::grapheme::boundaries(text).collect();
    // The last place that starts at or before dx…
    let (mut lo, mut hi) = (0, bounds.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if line.x_at(bounds[mid], m) <= dx {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    // …or the next one, when the pointer is past the letter's middle.
    if let Some(&next) = bounds.get(lo + 1) {
        let before = line.x_at(bounds[lo], m);
        let after = line.x_at(next, m);
        if dx - before > after - dx {
            return next;
        }
    }
    bounds[lo]
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Color;

    /// Every letter 10 px wide.
    struct Ten;
    impl Measure for Ten {
        fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 {
            text.chars().count() as f32 * 10.0
        }
    }

    fn style() -> TextStyle {
        TextStyle { size: 14.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false }
    }

    /// Lines 20 px tall from y = 100, text from x = 50.
    fn lines(texts: &[(&str, Join)]) -> Vec<Line> {
        texts.iter().enumerate().map(|(i, (t, join))| Line::plain((7, i as u32), (50.0, 100.0 + i as f32 * 20.0, 20.0), t.to_string(), style(), *join)).collect()
    }

    fn sample() -> Vec<Line> {
        lines(&[
            ("Можно запустить его самому:", Join::Para),
            ("sudo bash ~/.local/share/nova-scripts/format-kingston.sh", Join::Para),
            ("Или перезапустите NovaOS и скажите", Join::Para),
            ("мне, я попробую снова.", Join::Space),
        ])
    }

    fn select(sel: &mut Selection, from: (f32, f32), to: (f32, f32)) {
        sel.press(from, 1);
        sel.lay_out(1, sample(), &mut Ten);
        assert!(sel.drag_to(to));
        sel.release();
        sel.lay_out(1, sample(), &mut Ten);
    }

    #[test]
    fn a_drag_selects_letters_across_lines() {
        let mut sel = Selection::default();
        // From inside «запустить» (past the middle of «а»: before «п») to
        // after «sudo» on the next line.
        select(&mut sel, (50.0 + 78.0, 105.0), (50.0 + 41.0, 125.0));
        assert_eq!(sel.text().as_deref(), Some("пустить его самому:\n\nsudo"));
        // Dragging backwards selects the same.
        select(&mut sel, (50.0 + 41.0, 125.0), (50.0 + 78.0, 105.0));
        assert_eq!(sel.text().as_deref(), Some("пустить его самому:\n\nsudo"));
    }

    #[test]
    fn a_click_selects_nothing_and_clears() {
        let mut sel = Selection::default();
        select(&mut sel, (60.0, 105.0), (200.0, 105.0));
        assert!(sel.text().is_some());
        sel.press((80.0, 125.0), 1);
        sel.release();
        sel.lay_out(1, sample(), &mut Ten);
        assert_eq!(sel.text(), None);
    }

    #[test]
    fn past_the_text_the_drag_reaches_its_start_or_end() {
        let mut sel = Selection::default();
        select(&mut sel, (50.0 + 18.0 * 10.0, 145.0), (0.0, 400.0));
        assert_eq!(sel.text().as_deref(), Some("NovaOS и скажите мне, я попробую снова."));
        select(&mut sel, (50.0 + 50.0, 105.0), (900.0, 10.0));
        assert_eq!(sel.text().as_deref(), Some("Можно"));
    }

    #[test]
    fn double_click_picks_a_word_or_a_whole_path() {
        let mut sel = Selection::default();
        sel.press((50.0 + 120.0, 125.0), 2);
        sel.lay_out(1, sample(), &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("~/.local/share/nova-scripts/format-kingston.sh"));
        assert!(!sel.drag_to((300.0, 125.0)), "a double click does not drag");
        // The colon after a word stays out.
        sel.press((50.0 + 240.0, 105.0), 2);
        sel.lay_out(1, sample(), &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("самому"));
    }

    #[test]
    fn triple_click_picks_the_paragraph_across_its_wrapped_lines() {
        let mut sel = Selection::default();
        sel.press((60.0, 165.0), 3);
        sel.lay_out(1, sample(), &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("Или перезапустите NovaOS и скажите мне, я попробую снова."));
    }

    #[test]
    fn the_highlight_covers_the_letters_and_runs_past_a_line_it_leaves() {
        let mut sel = Selection::default();
        select(&mut sel, (50.0 + 78.0, 105.0), (50.0 + 41.0, 125.0));
        let lines = sample();
        let first = sel.highlight(&lines[0], &mut Ten).unwrap();
        assert_eq!((first.x, first.y, first.h), (50.0 + 80.0, 100.0, 20.0));
        assert_eq!(first.w, 27.0 * 10.0 - 80.0 + 5.0, "on to the line end and a bit past");
        let second = sel.highlight(&lines[1], &mut Ten).unwrap();
        assert_eq!((second.x, second.w), (50.0, 40.0));
        assert!(sel.highlight(&lines[2], &mut Ten).is_none());
    }

    #[test]
    fn another_layout_drops_the_selection_and_new_lines_keep_it() {
        let mut sel = Selection::default();
        select(&mut sel, (60.0, 105.0), (200.0, 105.0));
        // The agent writes on: more lines, same session and width.
        let mut more = sample();
        more.push(Line::plain((8, 0), (50.0, 200.0, 20.0), "Готово.", style(), Join::Para));
        sel.lay_out(1, more, &mut Ten);
        assert!(sel.text().is_some());
        // The window got narrower: lines wrap anew.
        sel.lay_out(2, sample(), &mut Ten);
        assert_eq!(sel.text(), None);
    }

    #[test]
    fn while_held_the_end_follows_the_pointer_as_the_text_scrolls() {
        let mut sel = Selection::default();
        sel.press((50.0, 105.0), 1);
        sel.lay_out(1, sample(), &mut Ten);
        sel.drag_to((50.0 + 50.0, 105.0));
        sel.lay_out(1, sample(), &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("Можно"));
        // The wheel scrolls one line up under the still pointer.
        let scrolled: Vec<Line> = sample().into_iter().map(|l| Line { y: l.y - 20.0, ..l }).collect();
        sel.lay_out(1, scrolled, &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("Можно запустить его самому:\n\nsudo "));
    }

    #[test]
    fn select_all_shift_click_and_clear() {
        let mut sel = Selection::default();
        assert!(!sel.select_all(), "no lines yet");
        sel.lay_out(1, sample(), &mut Ten);
        assert!(sel.select_all());
        let all = sel.text().unwrap();
        assert!(all.starts_with("Можно запустить") && all.ends_with("я попробую снова."), "{all}");
        // Shift+click moves the end; a drag goes on from there.
        sel.press((50.0, 105.0), 1);
        sel.release();
        sel.lay_out(1, sample(), &mut Ten);
        sel.extend_to((50.0 + 50.0, 105.0));
        sel.lay_out(1, sample(), &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("Можно"));
        assert!(sel.drag_to((50.0 + 40.0, 125.0)));
        sel.release();
        sel.lay_out(1, sample(), &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("Можно запустить его самому:\n\nsudo"));
        sel.clear();
        assert_eq!(sel.text(), None);
        sel.select_all();
        assert!(sel.text().is_some(), "the lines stay for the next ⌘A");
    }

    #[test]
    fn wrapped_words_glue_back_together() {
        let mut sel = Selection::default();
        sel.press((50.0, 105.0), 1);
        let glued = lines(&[("/home/dev/pro", Join::Para), ("jects/NovaOS", Join::Glue)]);
        sel.lay_out(1, glued.clone(), &mut Ten);
        sel.drag_to((900.0, 125.0));
        sel.release();
        sel.lay_out(1, glued, &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("/home/dev/projects/NovaOS"));
    }

    #[test]
    fn lines_placed_from_an_origin_select_and_light_up_there() {
        let mut sel = Selection::default();
        // The same lines laid out from (0, 0), the view scrolled to put them
        // where `sample` has them.
        let shifted: Arc<[Line]> = sample().into_iter().map(|l| Line { x: l.x - 50.0, y: l.y - 100.0, ..l }).collect();
        sel.press((50.0 + 78.0, 105.0), 1);
        sel.lay_out_at(1, shifted.clone(), (50.0, 100.0), &mut Ten);
        sel.drag_to((50.0 + 41.0, 125.0));
        sel.release();
        sel.lay_out_at(1, shifted.clone(), (50.0, 100.0), &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("пустить его самому:\n\nsudo"));
        let lit = sel.highlight(&shifted[0], &mut Ten).unwrap();
        assert_eq!((lit.x, lit.y), (50.0 + 80.0, 100.0), "the highlight is in the window, not at the origin");
    }

    #[test]
    fn letters_are_found_by_their_middle() {
        let l = |t: &str| Line::plain((0, 0), (0.0, 0.0, 20.0), t, style(), Join::Para);
        assert_eq!(letter_at(&l("abc"), 4.0, &mut Ten), 0);
        assert_eq!(letter_at(&l("abc"), 6.0, &mut Ten), 1);
        assert_eq!(letter_at(&l("абв"), 26.0, &mut Ten), "аб".len() + "в".len());
        assert_eq!(letter_at(&l("abc"), 99.0, &mut Ten), 3);
        assert_eq!(letter_at(&l("abc"), -5.0, &mut Ten), 0);
    }

    /// Letters 10 px wide, bold ones 20 px.
    struct Bold;
    impl Measure for Bold {
        fn text_width(&mut self, text: &str, st: &TextStyle) -> f32 {
            text.chars().count() as f32 * if st.weight > 500 { 20.0 } else { 10.0 }
        }
    }

    #[test]
    fn a_line_of_mixed_styles_finds_its_letters_by_their_runs() {
        // «ab» plain, «CD» bold from x 24 (a code plate's padding before it), «e» plain.
        let bold = TextStyle { weight: 600, ..style() };
        let mut line = Line::plain((1, 0), (100.0, 0.0, 20.0), "abCDe", style(), Join::Para);
        line.runs = vec![(0, style(), 0.0), (2, bold, 24.0), (4, style(), 68.0)];
        assert_eq!(line.x_at(3, &mut Bold), 44.0);
        assert_eq!(line.x_at(5, &mut Bold), 78.0);
        assert_eq!(letter_at(&line, 50.0, &mut Bold), 3, "inside the bold «D»: before it");
        assert_eq!(letter_at(&line, 70.0, &mut Bold), 4);
        let mut sel = Selection::default();
        sel.press((100.0 + 26.0, 10.0), 1);
        sel.lay_out(1, vec![line.clone()], &mut Bold);
        sel.drag_to((100.0 + 80.0, 10.0));
        sel.release();
        sel.lay_out(1, vec![line.clone()], &mut Bold);
        assert_eq!(sel.text().as_deref(), Some("CDe"));
        assert_eq!(sel.highlight(&line, &mut Bold).map(|r| (r.x, r.w)), Some((124.0, 54.0)));
    }

    #[test]
    fn copies_keep_list_marks_and_tables_paste_as_tab_separated_lines() {
        let at = |i: u32, x: f32, y: f32, t: &str, join, pre: &str| Line { pre: pre.into(), ..Line::plain((9, i), (x, y, 20.0), t, style(), join) };
        let lines = vec![
            at(0, 70.0, 0.0, "один", Join::Para, "- "),
            at(1, 90.0, 20.0, "вложенный", Join::Break, "  - "),
            at(2, 50.0, 40.0, "Имя", Join::Para, ""),
            at(3, 150.0, 40.0, "Размер", Join::Tab, ""),
            at(4, 50.0, 60.0, "a", Join::Break, ""),
            at(5, 150.0, 60.0, "1 ГБ", Join::Tab, ""),
        ];
        let mut sel = Selection::default();
        sel.lay_out(1, lines.clone(), &mut Ten);
        assert!(sel.select_all());
        assert_eq!(sel.text().as_deref(), Some("- один\n  - вложенный\n\nИмя\tРазмер\na\t1 ГБ"));
        // A word of one item: no mark.
        sel.press((70.0 + 5.0, 10.0), 2);
        sel.lay_out(1, lines.clone(), &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("один"));
        // A press in the second cell lands in it, not in the first.
        sel.press((150.0 + 25.0, 50.0), 2);
        sel.lay_out(1, lines, &mut Ten);
        assert_eq!(sel.text().as_deref(), Some("Размер"));
    }

}
