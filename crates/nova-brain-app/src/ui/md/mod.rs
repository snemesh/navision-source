// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An agent's answer drawn from its Markdown document
//! (`nova_brain::markdown`): blocks laid out as rows the transcript stacks
//! — lines of styled text (`inline`), list marks and checkboxes, rules,
//! code blocks with their strip and highlighting (`code`), tables
//! (`table`), SVG pictures, previews and images (`visual`) — plus the
//! backdrops that span rows (a code block's plate, a table's frame, a
//! quote's bar). An answer is laid out once per length, width and look and
//! kept (`cache`); drawing takes only the rows in view.

mod cache;
mod found;
pub(crate) mod code;
mod glyph;
pub(crate) mod inline;
mod table;
mod visual;

pub use cache::Rich;
pub(crate) use cache::Laid;

use super::B;
use crate::select::{Join, Line, LineKey};
use inline::Text;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::markdown::{Block, Doc, List, Style};
use nova_paint::{Icon, Ids, PlateStyle, TextStyle};
use nova_theme::Color;
use std::collections::HashSet;

/// Body text line.
pub(super) const LINE: f32 = 22.0;

/// A list item's mark, drawn left of its first line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Mark {
    /// By depth: •, ◦, ▪.
    Bullet(u8),
    Number(String),
    Task(bool),
}

/// A row of an answer.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MdRow {
    Text { t: Text, mark: Option<Mark> },
    Rule { x: f32 },
    Head(code::Head),
    Code(code::CodeLine),
    Table(table::Row),
    Picture(visual::Picture),
    Image(visual::Image),
    Gap,
}

/// What a backdrop is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum BackKind {
    Code,
    Table,
    Quote,
}

/// A backdrop under rows `from..to` of a laid answer, `x` and `w` from the
/// block's left.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Back {
    pub from: usize,
    pub to: usize,
    pub kind: BackKind,
    pub x: f32,
    pub w: f32,
}

/// The text styles of an answer, from the theme.
#[derive(Clone, Copy)]
pub(crate) struct Styles {
    pub body: TextStyle,
    /// How much larger than usual the text is («Внешний вид», [`crate::ui::read`]):
    /// lines and headings grow with it.
    pub k: f32,
    pub muted: Color,
    pub link: Color,
    pub dark: bool,
}

impl Styles {
    pub(super) fn of(b: &B) -> Self {
        let nova = b.theme.accent.nova;
        // On the dark theme the accent is lifted towards white to read as well.
        let link = if b.dark { nova.mix(Color::WHITE, 0.32) } else { nova };
        Self { body: b.read.style(b.ts(14.0, 400, b.text1())), k: b.read.k(), muted: b.text2(), link, dark: b.dark }
    }

    /// The text style of a run in `style` over `base`.
    pub fn look(&self, base: TextStyle, s: Style, link: bool) -> TextStyle {
        let mut t = base;
        if s.code {
            t.mono = true;
            t.size = (base.size * 0.9).max(11.0);
            t.weight = if s.bold { 600 } else { 400 };
        } else if s.bold {
            t.weight = if base.weight >= 600 { 700 } else { 600 };
        }
        t.italic = s.italic && !s.code;
        if link {
            t.color = self.link;
        }
        t
    }

    fn heading(&self, level: u8) -> (TextStyle, f32, f32) {
        let (size, weight, line, before) = match level {
            1 => (21.0, 650, 30.0, 22.0),
            2 => (18.0, 650, 27.0, 20.0),
            3 => (15.5, 600, 24.0, 16.0),
            _ => (14.0, 600, LINE, 14.0),
        };
        let color = if level >= 5 { self.muted } else { self.body.color };
        (TextStyle { size: size * self.k, weight, color, ..self.body }, line * self.k, before * self.k)
    }

    /// Style input of the layout cache.
    pub fn key(&self) -> [u32; 7] {
        let c = |c: Color| u32::from_le_bytes(c.to_rgba8());
        [c(self.body.color), c(self.muted), c(self.link), self.dark as u32, self.body.size.to_bits(), u32::from(self.body.read), 1]
    }
}

/// What a layout needs besides the document.
pub(crate) struct Env<'a> {
    pub styles: Styles,
    /// Blocks shown the other way (an SVG as code), by key.
    pub expanded: &'a HashSet<String>,
    /// The chat's folder: relative paths of pictures and file names
    /// start there.
    pub cwd: &'a str,
    /// Pixels per logical px.
    pub scale: f32,
}

/// Lays out one answer.
pub(crate) struct Lay<'a> {
    env: &'a Env<'a>,
    rich: Option<&'a cache::Pictures>,
    m: &'a mut dyn Measure,
    width: f32,
    /// For keys and block names: the entry, its session.
    seq: u64,
    session: u64,
    n: u32,
    blocks: u32,
    rows: Vec<(f32, MdRow)>,
    backs: Vec<Back>,
    /// Room owed before the next block.
    gap: f32,
    /// The last row is the room before a block: a block inside it (a
    /// quote's first paragraph) adds none of its own.
    fresh: bool,
    /// The next line's join to the text before.
    join: Join,
}

impl<'a> Lay<'a> {
    fn key(&mut self) -> LineKey {
        self.n += 1;
        (self.seq, self.n - 1)
    }

    /// A line of body text: [`LINE`], as much taller as the text is larger.
    fn line(&self) -> f32 {
        LINE * self.env.styles.k
    }

    fn push(&mut self, h: f32, row: MdRow) {
        self.rows.push((h, row));
        self.fresh = false;
    }

    /// Room before a block: what the last one owes, or `before`.
    fn space(&mut self, before: f32) {
        let g = self.gap.max(before);
        if !self.rows.is_empty() && g > 0.0 && !self.fresh {
            self.push(g, MdRow::Gap);
            self.fresh = true;
        }
        self.gap = 0.0;
    }

    fn text_lines(&mut self, inline: &nova_brain::markdown::Inline, x: f32, base: TextStyle, line_h: f32, pre: &str, mut mark: Option<Mark>) {
        let styles = self.env.styles;
        let look = move |s: Style, link: bool| styles.look(base, s, link);
        let first = std::mem::replace(&mut self.join, Join::Break);
        let (seq, mut n) = (self.seq, self.n);
        let mut keys = || {
            n += 1;
            (seq, n - 1)
        };
        let lines = inline::lines(inline, x, self.width - x, &look, first, pre, &mut keys, self.m);
        self.n = n;
        for t in lines {
            self.push(line_h, MdRow::Text { t, mark: mark.take() });
        }
    }

    fn blocks(&mut self, blocks: &[Block], x: f32, depth: Depth) {
        for block in blocks {
            self.block(block, x, depth);
        }
    }

    fn block(&mut self, block: &Block, x: f32, depth: Depth) {
        let styles = self.env.styles;
        let body = if depth.quote > 0 { TextStyle { color: styles.muted, ..styles.body } } else { styles.body };
        match block {
            Block::Heading { level, text } => {
                let (st, line, before) = styles.heading(*level);
                self.space(before);
                self.join = Join::Para;
                let st = if depth.quote > 0 { TextStyle { color: styles.muted, ..st } } else { st };
                self.text_lines(text, x, st, line, "", None);
                self.gap = 6.0;
            }
            Block::Para(p) => {
                self.space(10.0);
                self.join = Join::Para;
                self.text_lines(p, x, body, self.line(), &quote_pre(depth), None);
                self.gap = 10.0;
            }
            Block::List(list) => self.list(list, x, depth),
            Block::Quote(inner) => {
                self.space(10.0);
                let from = self.rows.len();
                self.blocks(inner, x + 16.0, Depth { quote: depth.quote + 1, ..depth });
                self.backs.push(Back { from, to: self.rows.len(), kind: BackKind::Quote, x, w: 3.0 });
                self.gap = 10.0;
            }
            Block::Rule => {
                self.space(8.0);
                self.push(17.0, MdRow::Rule { x });
                self.gap = 8.0;
                self.join = Join::Para;
            }
            Block::Table(t) => {
                self.space(12.0);
                table::lay(self, t, x);
                self.gap = 12.0;
                self.join = Join::Para;
            }
            Block::Code(c) => {
                self.space(12.0);
                self.blocks += 1;
                visual::code_block(self, c, x);
                self.gap = 12.0;
                self.join = Join::Para;
            }
            Block::Image { alt, src } => {
                self.space(10.0);
                visual::image(self, alt, src, x);
                self.gap = 10.0;
            }
        }
    }

    fn list(&mut self, list: &List, x: f32, depth: Depth) {
        self.space(if depth.list > 0 { 4.0 } else { 10.0 });
        let styles = self.env.styles;
        // The marks' column: as wide as the widest number.
        let numbers: Vec<String> = list.items.iter().enumerate().map(|(i, _)| list.start.map(|s| format!("{}.", s + i as u64)).unwrap_or_default()).collect();
        let tasks = list.items.iter().any(|i| i.task.is_some());
        let num_w = numbers.iter().map(|n| self.m.text_width(n, &styles.body)).fold(0.0, f32::max);
        let hang = if tasks { 24.0 } else if list.start.is_some() { (num_w + 8.0).max(20.0) } else { 18.0 };
        let indent = "  ".repeat(depth.list as usize);
        for (i, item) in list.items.iter().enumerate() {
            if i > 0 {
                self.space(4.0);
            }
            let (mark, pre) = match (item.task, list.start) {
                (Some(done), _) => (Mark::Task(done), format!("{indent}- [{}] ", if done { 'x' } else { ' ' })),
                (None, Some(_)) => (Mark::Number(numbers[i].clone()), format!("{indent}{} ", numbers[i])),
                (None, None) => (Mark::Bullet(depth.list), format!("{indent}- ")),
            };
            let inner = Depth { list: depth.list + 1, ..depth };
            let tx = x + hang;
            let mut blocks = item.blocks.iter();
            match blocks.next() {
                Some(Block::Para(p)) => {
                    self.join = if self.rows.is_empty() || i == 0 && depth.list == 0 { Join::Para } else { Join::Break };
                    let base = if item.task == Some(true) || depth.quote > 0 { TextStyle { color: styles.muted, ..styles.body } } else { styles.body };
                    self.text_lines(p, tx, base, self.line(), &pre, Some(mark));
                    self.gap = 0.0;
                }
                Some(other) => {
                    // An item that starts with a block of its own: the mark on
                    // an empty line, then the block.
                    self.push(self.line(), MdRow::Text { t: Text { text: String::new(), runs: Vec::new(), x: tx, key: (u64::MAX, 0), join: Join::Break, pre: String::new() }, mark: Some(mark) });
                    self.block(other, tx, inner);
                }
                None => self.push(self.line(), MdRow::Text { t: Text { text: String::new(), runs: Vec::new(), x: tx, key: (u64::MAX, 0), join: Join::Break, pre: String::new() }, mark: Some(mark) }),
            }
            for b in blocks {
                if matches!(b, Block::Para(_)) {
                    self.space(6.0);
                    self.join = Join::Para;
                    if let Block::Para(p) = b {
                        let base = if depth.quote > 0 { TextStyle { color: styles.muted, ..styles.body } } else { styles.body };
                        self.text_lines(p, tx, base, self.line(), "", None);
                    }
                } else {
                    self.block(b, tx, inner);
                }
            }
            self.gap = 0.0;
        }
        self.gap = if depth.list > 0 { 2.0 } else { 10.0 };
        self.join = Join::Para;
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Depth {
    list: u8,
    quote: u8,
}

/// What a copy puts before a quoted paragraph.
fn quote_pre(d: Depth) -> String {
    "> ".repeat(d.quote as usize)
}

/// Lay out `doc`, entry `seq` of `session`, `width` wide.
pub(crate) fn lay(doc: &Doc, (session, seq): (u64, u64), width: f32, env: &Env, pictures: Option<&cache::Pictures>, m: &mut dyn Measure) -> Laid {
    let mut l = Lay { env, rich: pictures, m, width, seq, session, n: 0, blocks: 0, rows: Vec::new(), backs: Vec::new(), gap: 0.0, fresh: false, join: Join::Para };
    l.blocks(&doc.blocks, 0.0, Depth::default());
    Laid { rows: l.rows, backs: l.backs }
}

/// The lines of row `row` as the selection sees them, drawn from `x0` at `y`.
pub(crate) fn selectable(row: &MdRow, x0: f32, y: f32, h: f32, out: &mut Vec<Line>) {
    match row {
        MdRow::Text { t, .. } if t.key.0 != u64::MAX => out.push(t.line(x0, y, h)),
        MdRow::Code(c) => out.push(c.t.line(x0, y, h)),
        MdRow::Table(r) => r.selectable(x0, y, out),
        _ => {}
    }
}

/// Draw row `row` in `r` (x: the answer's left); `clip`: the view, which
/// a picture may stand partly out of.
pub(crate) fn draw(b: &mut B, row: &MdRow, r: RectF, clip: RectF, copied: Option<LineKey>, m: &mut dyn Measure) {
    let hover = b.hover;
    match row {
        MdRow::Gap => {}
        MdRow::Text { t, mark } => {
            if let Some(mark) = mark {
                draw_mark(b, mark, t.x, r, t.runs.first().map(|r| r.style), m);
            }
            inline::draw(b, t, r, hover);
        }
        MdRow::Rule { x } => {
            let c = b.text1().with_alpha(if b.dark { 0.16 } else { 0.12 });
            b.plate("md-rule", RectF::new(r.x + x, r.y + (r.h / 2.0).floor(), r.w - x, 1.0), PlateStyle::fill(0.0, c, c));
        }
        MdRow::Head(h) => code::head(b, h, r, copied, m),
        MdRow::Code(c) => code::line(b, c, r, m),
        MdRow::Table(t) => table::draw(b, t, r, hover),
        MdRow::Picture(p) => visual::picture_row(b, p, r, clip, m),
        MdRow::Image(i) => visual::image_row(b, i, r, m),
    }
}

/// May row `row` be drawn in part, cut to the view? (Pictures: they are tall.)
pub(crate) fn tall(row: &MdRow) -> bool {
    matches!(row, MdRow::Picture(_))
}

/// A list mark left of a line at `tx` in `r`.
fn draw_mark(b: &mut B, mark: &Mark, tx: f32, r: RectF, style: Option<TextStyle>, m: &mut dyn Measure) {
    let body = Styles::of(b).body;
    let x = r.x + tx;
    match mark {
        Mark::Bullet(depth) => {
            let c = b.text2();
            let cy = r.y + r.h / 2.0;
            let s = if *depth % 3 == 2 { 4.5 } else { 5.0 };
            let rect = RectF::new(x - 12.0 - s / 2.0, cy - s / 2.0, s, s);
            match depth % 3 {
                0 => b.plate("md-dot", rect, PlateStyle::fill(s / 2.0, c, c)),
                1 => b.plate("md-ring", rect, PlateStyle { ring: c, ring_w: 1.2, ..PlateStyle::fill(s / 2.0, Color::TRANSPARENT, Color::TRANSPARENT) }),
                _ => b.plate("md-square", rect, PlateStyle::fill(1.0, c, c)),
            }
        }
        Mark::Number(n) => {
            let st = TextStyle { color: b.text2(), ..style.map_or(body, |s| TextStyle { weight: 400, italic: false, mono: false, ..s }) };
            let w = m.text_width(n, &st);
            b.line(x - 7.0 - w, r.y, r.h, n.clone(), st);
        }
        Mark::Task(done) => {
            let side = 15.0;
            let rect = RectF::new(x - side - 8.0, r.y + (r.h - side) / 2.0, side, side);
            if *done {
                let c = b.theme.accent.chosen[1];
                b.plate("md-task", rect, PlateStyle::fill(4.5, b.theme.accent.chosen[0], c));
                b.icon(RectF::new(rect.x + 2.5, rect.y + 2.5, 10.0, 10.0), Icon::Check, b.theme.accent.on_accent);
            } else {
                let fill = if b.dark { Color::WHITE.with_alpha(0.06) } else { Color::WHITE.with_alpha(0.7) };
                b.plate("md-task", rect, PlateStyle { ring: b.text2().with_alpha(0.55), ring_w: 1.2, ..PlateStyle::fill(4.5, fill, fill) });
            }
        }
    }
}

/// A row of an answer in view: its index, top and height.
pub(crate) type Span = (usize, f32, f32);

/// Draw the backdrops of a laid answer: `spans` are the rows of it in view
/// as (index, y, h); `x0` the answer's left, `width` its width.
pub(crate) fn backs(b: &mut B, laid: &Laid, spans: &[Span], x0: f32, width: f32) {
    for back in &laid.backs {
        let mut top = f32::MAX;
        let mut bottom = f32::MIN;
        let mut solid = false;
        for &(i, y, h) in spans {
            if i >= back.from && i < back.to {
                top = top.min(y);
                bottom = bottom.max(y + h);
                solid |= !matches!(laid.rows.get(i), Some((_, MdRow::Gap)));
            }
        }
        // Only its padding in view (the room under a block's last line):
        // no plate floating on its own.
        if top >= bottom || !solid {
            continue;
        }
        let r = RectF::new(x0 + back.x, top, if back.w > 0.0 { back.w } else { width - back.x }, bottom - top);
        // Named by its answer (laid out once, kept) and where it starts in it.
        let was = b.ids.item(Some(Ids::key(&(std::ptr::from_ref(laid) as usize, back.from))));
        match back.kind {
            BackKind::Code => code::backdrop(b, r),
            BackKind::Table => table::backdrop(b, r),
            BackKind::Quote => {
                let c = b.theme.accent.agent_from.with_alpha(if b.dark { 0.55 } else { 0.45 });
                b.plate("md-quote", r, PlateStyle::fill(1.5, c, c));
            }
        }
        b.ids.item(was);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::markdown::parse;
    use nova_theme::{Mode, Theme};

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    const RICH: &str = include_str!("../../../examples/rich.md");

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap()
    }

    fn styles(theme: &Theme) -> Styles {
        let p = theme.palette(Mode::Light);
        Styles { body: TextStyle { size: 14.0, weight: 400, color: p.text, mono: false, read: 0, tracking: 0.0, italic: false }, k: 1.0, muted: p.text_secondary, link: theme.accent.nova, dark: false }
    }

    fn laid(md: &str, width: f32) -> Laid {
        let theme = theme();
        let expanded = HashSet::new();
        let env = Env { styles: styles(&theme), expanded: &expanded, cwd: "/home/dev", scale: 1.0 };
        lay(&parse(md), (1, 7), width, &env, None, &mut Mono)
    }

    fn texts(l: &Laid) -> Vec<(&Text, Option<&Mark>)> {
        l.rows.iter().filter_map(|(_, r)| if let MdRow::Text { t, mark } = r { Some((t, mark.as_ref())) } else { None }).collect()
    }

    #[test]
    fn lists_nest_with_hanging_marks_and_copy_their_marks() {
        let l = laid("1. первый\n   - вложенный\n     - глубже\n2. второй\n\n- [x] сделано\n- [ ] нет", 600.0);
        let t = texts(&l);
        let marks: Vec<Mark> = t.iter().filter_map(|(_, m)| m.cloned()).collect();
        assert_eq!(marks, [Mark::Number("1.".into()), Mark::Bullet(1), Mark::Bullet(2), Mark::Number("2.".into()), Mark::Task(true), Mark::Task(false)]);
        let pres: Vec<&str> = t.iter().map(|(t, _)| t.pre.as_str()).collect();
        assert_eq!(pres, ["1. ", "  - ", "    - ", "2. ", "- [x] ", "- [ ] "]);
        assert!(t[0].0.x < t[1].0.x && t[1].0.x < t[2].0.x, "deeper items hang further right");
        assert_eq!(t[0].0.x, t[3].0.x, "items of one list line up");
        assert_eq!(t[4].0.runs[0].style.color, theme().palette(Mode::Light).text_secondary, "a done task reads muted");
    }

    #[test]
    fn quotes_get_bars_and_muted_text_headings_their_scale() {
        let l = laid("# Заголовок\n\n> цитата\n>> глубже\n\nтекст", 600.0);
        let quotes: Vec<&Back> = l.backs.iter().filter(|b| b.kind == BackKind::Quote).collect();
        assert_eq!(quotes.len(), 2, "a bar per level");
        let t = texts(&l);
        assert_eq!(t[0].0.runs[0].style.size, 21.0);
        let theme = theme();
        let p = theme.palette(Mode::Light);
        assert_eq!(t[1].0.runs[0].style.color, p.text_secondary);
        assert_eq!(t[3].0.runs[0].style.color, p.text, "after the quote, plain text again");
        assert_eq!(t[1].0.pre, "> ");
        assert!(t[2].0.x > t[1].0.x, "a deeper quote sits further right");
    }

    #[test]
    fn a_table_is_a_strip_rows_and_a_frame_and_copies_as_tsv() {
        let md = "| Имя | Заметка |\n|:--|--:|\n| a | очень длинная заметка, которая не влезет в узкую колонку и перенесётся |\n| b | 1 |";
        let l = laid(md, 300.0);
        let head = l.rows.iter().find_map(|(_, r)| if let MdRow::Head(h) = r { Some(h) } else { None }).expect("a strip");
        assert!(matches!(&head.buttons[..], [code::Btn::Copy(tsv)] if tsv.starts_with("Имя\tЗаметка\na\t")));
        let rows: Vec<(f32, &table::Row)> = l.rows.iter().filter_map(|(h, r)| if let MdRow::Table(t) = r { Some((*h, t)) } else { None }).collect();
        assert_eq!(rows.len(), 3);
        assert!(rows[0].1.head && !rows[1].1.zebra && rows[2].1.zebra);
        assert!(rows[1].0 > rows[2].0, "the long cell wraps: its row is taller");
        let total: f32 = rows[0].1.cols.iter().map(|c| c.1).sum();
        assert!(total <= 300.0 + 0.01, "{total}");
        let right = &rows[2].1.cells[1][0];
        let (cx, cw) = rows[2].1.cols[1];
        assert!((right.x + right.width() - (cx + cw - 12.0)).abs() < 0.5, "«--:» aligns right");
        let mut lines = Vec::new();
        rows[1].1.selectable(0.0, 0.0, &mut lines);
        assert_eq!(lines[0].join, Join::Break);
        assert_eq!(lines.iter().find(|l| l.x > 50.0).map(|l| l.join), Some(Join::Tab));
        assert!(l.backs.iter().any(|b| b.kind == BackKind::Table));
    }

    #[test]
    fn the_rich_answer_fits_its_width_at_every_size() {
        for width in [760.0, 520.0, 360.0] {
            let l = laid(RICH, width);
            for (h, row) in &l.rows {
                assert!(*h > 0.0);
                match row {
                    MdRow::Text { t, .. } => assert!(t.x + t.width() <= width + 0.5, "{width}: «{}» runs past the edge", t.text),
                    MdRow::Code(c) => assert!(c.t.x + c.t.width() <= width - code::INSET + 0.5, "{width}: code «{}» runs past", c.t.text),
                    MdRow::Table(r) => {
                        let (x, w) = *r.cols.last().unwrap();
                        assert!(x + w <= width + 0.5, "{width}: the table is wider than the answer");
                        for (cell, &(cx, cw)) in r.cells.iter().zip(r.cols.iter()) {
                            for (k, t) in cell.iter().enumerate() {
                                assert!(t.x + t.width() <= cx + cw + 0.5, "{width}: «{}» leaves its cell", t.text);
                                let soft = k > 0 && cell[k - 1].text.ends_with(['-', '/', '_', '.']);
                                assert!(width < 500.0 || t.join != Join::Glue || soft, "{width}: «{}» broke inside a word", t.text);
                            }
                        }
                    }
                    _ => {}
                }
            }
            let kinds = |f: fn(&MdRow) -> bool| l.rows.iter().filter(|(_, r)| f(r)).count();
            assert_eq!(kinds(|r| matches!(r, MdRow::Head(_))), 9, "a strip per code block and table");
            assert_eq!(kinds(|r| matches!(r, MdRow::Rule { .. })), 1);
        }
    }

    #[test]
    fn an_answer_streaming_in_lays_out_at_every_length() {
        let cuts: Vec<usize> = RICH.char_indices().map(|(i, _)| i).step_by(13).collect();
        for at in cuts {
            let l = laid(&RICH[..at], 480.0);
            let mut keys: Vec<LineKey> = Vec::new();
            for (_, r) in &l.rows {
                let mut lines = Vec::new();
                selectable(r, 0.0, 0.0, 20.0, &mut lines);
                keys.extend(lines.iter().map(|l| l.key));
            }
            assert!(keys.windows(2).all(|w| w[0] < w[1]), "keys go in reading order at {at}");
        }
    }

    /// Its pictures and highlights taken in, once the workers' jobs (counted by `wake`) are done.
    fn pump(rich: &mut Rich, wake: &nova_app::Waker) {
        nova_app::prints::rest(wake);
        rich.pump();
    }

    #[test]
    fn an_svg_is_a_picture_and_a_broken_one_falls_back_to_its_code() {
        let theme = theme();
        let expanded = HashSet::new();
        let env = Env { styles: styles(&theme), expanded: &expanded, cwd: "/", scale: 1.0 };
        let wake = nova_app::prints::waker();
        let mut rich = Rich::new(wake.clone());
        let good = "```svg\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"50\"><rect width=\"100\" height=\"50\"/></svg>\n```";
        let l = rich.laid((1, 1), good, 600.0, &env, 0, &mut Mono);
        let pic = l.rows.iter().find_map(|(_, r)| if let MdRow::Picture(p) = r { Some(p.clone()) } else { None }).expect("drawn as a picture");
        assert_eq!((pic.w, pic.h), (100.0, 50.0), "room for the size it asks");
        assert!(l.rows.iter().any(|(_, r)| matches!(r, MdRow::Head(h) if h.buttons.iter().any(|b| matches!(b, code::Btn::Toggle { label: "Код", .. })))));
        rich.svg.get(&pic.key);
        pump(&mut rich, &wake);
        assert!(matches!(rich.svg.peek(&pic.key), Some(Ok(_))));
        let broken = "```svg\n<svg><rect\n```";
        let l = rich.laid((1, 2), broken, 600.0, &env, 0, &mut Mono);
        let key = l.rows.iter().find_map(|(_, r)| if let MdRow::Picture(p) = r { Some(p.key.clone()) } else { None }).expect("a picture until it is known to fail");
        rich.svg.get(&key);
        pump(&mut rich, &wake);
        let l = rich.laid((1, 2), broken, 600.0, &env, 0, &mut Mono);
        assert!(!l.rows.iter().any(|(_, r)| matches!(r, MdRow::Picture(_))), "it failed: the code shows");
        assert!(l.rows.iter().any(|(_, r)| matches!(r, MdRow::Code(c) if c.t.text == "<svg><rect")));
        // Toggled to its code, a good picture shows code too.
        let toggled: HashSet<String> = ["code:1:1:1".to_string()].into();
        let env = Env { expanded: &toggled, ..env };
        let l = rich.laid((1, 1), good, 600.0, &env, 1, &mut Mono);
        assert!(l.rows.iter().any(|(_, r)| matches!(r, MdRow::Code(_))) && !l.rows.iter().any(|(_, r)| matches!(r, MdRow::Picture(_))));
    }

    #[test]
    fn code_is_plain_until_highlighted_and_layouts_are_kept() {
        let theme = theme();
        let expanded = HashSet::new();
        let env = Env { styles: styles(&theme), expanded: &expanded, cwd: "/", scale: 1.0 };
        let wake = nova_app::prints::waker();
        let mut rich = Rich::new(wake.clone());
        let md = "```rust\nfn main() { let x = 1; }\n```";
        let l = rich.laid((1, 1), md, 600.0, &env, 0, &mut Mono);
        assert!(std::sync::Arc::ptr_eq(&l, &rich.laid((1, 1), md, 600.0, &env, 0, &mut Mono)), "the same answer, width and look: kept");
        assert!(!std::sync::Arc::ptr_eq(&l, &rich.laid((1, 1), md, 500.0, &env, 0, &mut Mono)), "another width: laid out anew");
        let line = l.rows.iter().find(|(_, r)| matches!(r, MdRow::Code(_))).map(|(_, r)| r.clone()).unwrap();
        let draw_texts = |rich: &mut Rich| {
            let (mut out, mut hits) = (Vec::new(), Vec::new());
            let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: Some(rich), hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
            let r = RectF::new(0.0, 0.0, 600.0, code::LINE);
            draw(&mut b, &line, r, r, None, &mut Mono);
            out.iter().filter(|p| matches!(p, nova_paint::Prim::Text { .. })).count()
        };
        assert_eq!(draw_texts(&mut rich), 1, "plain while the worker highlights");
        pump(&mut rich, &wake);
        assert!(draw_texts(&mut rich) > 3, "then piece by piece in colour");
    }
}
