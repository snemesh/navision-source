// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A text field of the shell's panels, drawn from what the compositor keeps
//! of it ([`FieldView`]: the text, the caret and the selection of its
//! `nova_edit::Field`): a white well, the text — or its dots, for a key —
//! the selection behind it and a still caret (nothing blinks: nothing
//! wakes the compositor while the user only looks). One line scrolls to
//! keep the caret in view; more lines wrap at words. A press anywhere on
//! the text puts the caret at the nearest boundary: each boundary has a
//! hit of its own.

use super::*;
pub use nova_settings::FieldId;
use nova_settings::Field;

mod laid;
pub use laid::{FieldLaid, FieldTop};

/// What a field shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FieldView<'a> {
    pub text: &'a str,
    /// The caret and the other end of the selection, bytes into `text`.
    pub caret: usize,
    pub anchor: usize,
    pub focused: bool,
    /// Dots instead of the text (a key).
    pub masked: bool,
    pub placeholder: &'a str,
}

impl<'a> FieldView<'a> {
    /// What `f` shows.
    pub fn of(f: &'a Field) -> Self {
        FieldView { text: &f.text, caret: f.caret, anchor: f.anchor, focused: f.focused, masked: f.masked, placeholder: &f.placeholder }
    }
}

/// Geometry of fields.
pub(super) mod geo {
    pub const PAD: f32 = 10.0;
    pub const LINE: f32 = 18.0;
    pub const TEXT: f32 = 13.5;
    pub const RADIUS: f32 = 9.0;
    /// One line's height.
    pub const H: f32 = 32.0;

    /// The height of a field of `lines` lines.
    pub fn height(lines: usize) -> f32 {
        if lines <= 1 { H } else { lines as f32 * LINE + 2.0 * 8.0 }
    }
}

/// A line of the field as laid out: its bytes in the shown text and where
/// each boundary is from the line's left.
struct Line {
    range: std::ops::Range<usize>,
    stops: Vec<(usize, f32)>,
}

/// `shown` (the text or its dots) laid into lines `width` wide: words wrap,
/// a word wider than a line breaks at a letter, `\n` ends a line.
fn lay(shown: &str, width: f32, st: &TextStyle, wrap: bool, m: &mut dyn Measure) -> Vec<Line> {
    let mut lines = Vec::new();
    let (mut start, mut x, mut stops, mut last_space) = (0usize, 0.0f32, vec![(0usize, 0.0f32)], None::<usize>);
    // By letters a reader sees (`nova_edit::grapheme`): a caret never
    // stands inside 👍🏽 or a letter with a combining mark.
    let bounds: Vec<usize> = nova_edit::grapheme::boundaries(shown).collect();
    let widths = widths(shown, &bounds, wrap, st, m);
    for (pair, w) in bounds.windows(2).zip(widths) {
        let (i, end) = (pair[0], pair[1]);
        let piece = &shown[i..end];
        if piece == "\n" && wrap {
            lines.push(Line { range: start..i, stops: std::mem::take(&mut stops) });
            start = end;
            x = 0.0;
            stops = vec![(end, 0.0)];
            last_space = None;
            continue;
        }
        if wrap && x + w > width && end - start > piece.len() {
            // Back to the last space, else break here.
            let cut = last_space.filter(|&s| s > start).unwrap_or(i);
            let keep: Vec<(usize, f32)> = stops.iter().copied().filter(|(b, _)| *b <= cut).collect();
            lines.push(Line { range: start..cut, stops: keep });
            let shift = stops.iter().find(|(b, _)| *b == cut).map_or(0.0, |(_, x)| *x);
            stops = stops.into_iter().filter(|(b, _)| *b >= cut).map(|(b, sx)| (b, sx - shift)).collect();
            if stops.first().map(|(b, _)| *b) != Some(cut) {
                stops.insert(0, (cut, 0.0));
            }
            start = cut;
            x = stops.last().map_or(0.0, |(_, sx)| *sx);
            last_space = None;
        }
        x += w;
        stops.push((end, x));
        if piece == " " {
            last_space = Some(end);
        }
    }
    lines.push(Line { range: start..shown.len(), stops });
    lines
}

/// How wide each letter of `shown` (between `bounds`) is where it stands:
/// from one shaping of its line ([`Measure::caret_stops`]), as the text is
/// drawn — kerning and ligatures included (#1039). Letters measured one by
/// one summed to a caret that left the text behind, further with every
/// letter, and cost a measure each per frame. A line that does not run
/// left to right only is measured letter by letter, as before.
fn widths(shown: &str, bounds: &[usize], wrap: bool, st: &TextStyle, m: &mut dyn Measure) -> Vec<f32> {
    let mut out = Vec::with_capacity(bounds.len());
    let lines: Vec<&str> = if wrap { shown.split_inclusive('\n').collect() } else { vec![shown] };
    for line in lines {
        let (text, ended) = match line.strip_suffix('\n').filter(|_| wrap) {
            Some(text) => (text, true),
            None => (line, false),
        };
        let stops = m.caret_stops(text, st);
        if stops.windows(2).all(|p| p[1].1 >= p[0].1) {
            out.extend(stops.windows(2).map(|p| p[1].1 - p[0].1));
        } else {
            out.extend(stops.windows(2).map(|p| m.text_width(&text[p[0].0..p[1].0], st)));
        }
        if ended {
            out.push(0.0);
        }
    }
    // A break that is not a letter of its own («\r\n»): the lines' letters
    // are not the text's, so each is measured where the text has it.
    if out.len() + 1 != bounds.len() {
        return bounds.windows(2).map(|p| m.text_width(&shown[p[0]..p[1]], st)).collect();
    }
    out
}

/// Bytes of one text to bytes of another.
type Map<'v> = Box<dyn Fn(usize) -> usize + 'v>;

/// The shown text and how a byte of the real text maps into it, and back.
fn shown<'v>(v: &'v FieldView<'_>) -> (String, Map<'v>, Map<'v>) {
    if v.masked {
        // One dot per letter, as the reader counts them.
        let letters = |t: &str| nova_edit::grapheme::boundaries(t).count().saturating_sub(1);
        let dots = "•".repeat(letters(v.text));
        let dot = '•'.len_utf8();
        let to = move |b: usize| letters(&v.text[..nova_edit::grapheme::floor(v.text, b)]) * dot;
        let back = move |s: usize| nova_edit::grapheme::boundaries(v.text).nth(s / dot).unwrap_or(v.text.len());
        (dots, Box::new(to), Box::new(back))
    } else {
        (v.text.to_string(), Box::new(|b| b), Box::new(|s| s))
    }
}

/// A placeholder's colour. On the dark theme the field is lighter than the
/// glass round it and the secondary text on it fell to 2.3:1; the primary
/// text at 70 % reads at about 3.7:1 there and still apart from typed text.
fn placeholder_color(text: Color, text2: Color, dark: bool) -> Color {
    if dark { text.with_alpha(0.7) } else { text2.with_alpha(0.8) }
}

/// Which lines of a field are drawn: `lines` from line `first`, wrapped at
/// words or one line scrolled sideways; the caret and the selection's
/// other end, in bytes of the shown text.
struct Rows {
    lines: usize,
    first: usize,
    wrap: bool,
    marks: (usize, usize),
}

impl Ctx<'_, '_> {
    /// Field `id` of `lines` lines in `rect`; a press at a boundary does
    /// `action(byte)`. Returns its rect.
    pub(super) fn field(&mut self, id: &str, rect: RectF, v: &FieldView, lines: usize, action: &dyn Fn(usize) -> Action, m: &mut dyn Measure) -> RectF {
        self.field_sized(id, rect, v, (lines, lines), action, m)
    }

    /// Field `id` that shows `lines.0` lines at least and grows with its
    /// text up to `lines.1`, then scrolls (by the wheel, and to keep the
    /// caret in view: [`ShellInput::field_tops`]). Returns its rect, as
    /// tall as it grew; what it laid out goes to [`Scene::fields`].
    pub(super) fn field_sized(
        &mut self, id: &str, rect: RectF, v: &FieldView, lines: (usize, usize), action: &dyn Fn(usize) -> Action, m: &mut dyn Measure,
    ) -> RectF {
        let (least, most) = (lines.0.max(1), lines.1.max(lines.0).max(1));
        let st = self.ts(geo::TEXT, 400, self.text_color());
        let (text, to_shown, from_shown) = shown(v);
        let wrap = most > 1;
        let width = rect.w - 2.0 * geo::PAD;
        let laid = lay(&text, width, &st, wrap, m);
        let lines = if wrap { laid.len().clamp(least, most) } else { 1 };
        let rect = if lines > least { RectF { h: geo::height(lines).max(rect.h), ..rect } } else { rect };
        let caret = to_shown(v.caret);
        let caret_line = laid.iter().rposition(|l| l.range.start <= caret).unwrap_or(0);
        let top = self.input.field_tops.iter().find(|(f, _)| f == id).map(|(_, t)| *t);
        let first = if wrap { laid::first_line(top, caret_line, laid.len(), lines) } else { 0 };
        let marks = (caret, to_shown(v.anchor));
        self.field_drawn(id, rect, v, Rows { lines, first, wrap, marks }, (&text, &laid, &from_shown), action, m);
        rect
    }

    /// Draw field `id` laid out as `lay` (the shown text, its lines and the
    /// map back to the field's bytes), the lines `rows` says.
    #[allow(clippy::too_many_arguments)] // the field, its lines and the map back to its text
    fn field_drawn(
        &mut self, id: &str, rect: RectF, v: &FieldView, rows: Rows, lay: (&str, &[Line], &Map), action: &dyn Fn(usize) -> Action, m: &mut dyn Measure,
    ) {
        let Rows { lines, first, wrap, marks: (caret, anchor) } = rows;
        let (text, laid, from_shown) = lay;
        let accent = self.accent();
        if v.focused {
            self.shadows(&format!("{id}-ring"), rect, geo::RADIUS, &[(0.0, 0.0, 3.5, accent[1].with_alpha(if self.dark() { 0.55 } else { 0.35 }))]);
        }
        let ring = if v.focused { accent[1].with_alpha(0.8) } else { self.pal().hair };
        let style = PlateStyle { ring, ..self.chip(geo::RADIUS) };
        self.plate(id.to_string(), rect, style);
        let st = self.ts(geo::TEXT, 400, self.text_color());
        let inner = RectF::new(rect.x + geo::PAD, rect.y + if !wrap { (rect.h - geo::LINE) / 2.0 } else { 8.0 }, rect.w - 2.0 * geo::PAD, rect.h);
        let ty = |line: usize| inner.y + line as f32 * geo::LINE + (geo::LINE - geo::TEXT * 1.3) / 2.0;

        let single = !wrap;
        let line_x = |line: &Line, caret: usize| -> f32 {
            if !single {
                return 0.0;
            }
            let at = line.stops.iter().find(|(b, _)| *b >= caret).map_or(0.0, |(_, x)| *x);
            (at - inner.w + 2.0).max(0.0)
        };
        self.fields.push(FieldLaid {
            id: id.to_string(), action: action(0), rect, origin: (inner.x, inner.y), first, shown: lines,
            lines: laid.iter().map(|l| {
                let dx = line_x(l, caret);
                (from_shown(l.range.start)..from_shown(l.range.end), l.stops.iter().map(|(b, x)| (from_shown(*b), x - dx)).collect())
            }).collect(),
        });
        if v.text.is_empty() {
            let ps = self.ts(geo::TEXT, 400, placeholder_color(self.text_color(), self.text2(), self.dark()));
            self.text((inner.x, ty(0)), m.ellipsize(v.placeholder, inner.w, &ps), ps);
            if v.focused {
                self.plate(format!("{id}-caret"), RectF::new(inner.x, inner.y + 1.0, 1.5, geo::LINE - 2.0), PlateStyle::fill(0.75, accent[1], accent[1]));
            }
            self.hits.push(Hit { rect, action: action(0) });
            return;
        }

        let caret_line = laid.iter().rposition(|l| l.range.start <= caret).unwrap_or(0);
        let (lo, hi) = (caret.min(anchor), caret.max(anchor));
        // The hits of the first and the last line drawn: their bands reach
        // the field's top and bottom, so all of it takes a click (as an
        // empty one does), not only the lines with text.
        let (mut first_hits, mut last_hits) = (None, None);
        for (row, line) in laid.iter().enumerate().skip(first).take(lines.max(1)) {
            // One line scrolls sideways so the caret stays in view.
            let scroll = line_x(line, caret);
            let y = inner.y + (row - first) as f32 * geo::LINE;
            let visible: Vec<(usize, f32)> = line.stops.iter().map(|(b, x)| (*b, x - scroll)).filter(|(_, x)| *x >= -0.5 && *x <= inner.w + 0.5).collect();
            let (Some(&(vs, _)), Some(&(ve, _))) = (visible.first(), visible.last()) else { continue };
            if hi > lo {
                let (a, b) = (lo.max(vs), hi.min(ve));
                if a < b {
                    let xa = visible.iter().find(|(s, _)| *s >= a).map_or(0.0, |(_, x)| *x);
                    let xb = visible.iter().find(|(s, _)| *s >= b).map_or(inner.w, |(_, x)| *x);
                    let sel = accent[1].with_alpha(if self.dark() { 0.45 } else { 0.25 });
                    self.plate(format!("{id}-sel-{row}"), RectF::new(inner.x + xa, y + 1.0, xb - xa, geo::LINE - 2.0), PlateStyle::fill(3.0, sel, sel));
                }
            }
            let x0 = visible[0].1;
            self.text((inner.x + x0, ty(row - first)), text[vs..ve].to_string(), st);
            if v.focused && caret >= line.range.start && caret <= line.range.end && row == caret_line {
                if let Some((_, cx)) = visible.iter().find(|(b, _)| *b == caret) {
                    self.plate(format!("{id}-caret"), RectF::new(inner.x + cx - 0.75, y + 1.0, 1.5, geo::LINE - 2.0), PlateStyle::fill(0.75, accent[1], accent[1]));
                }
            }
            // A hit per boundary, from halfway to the one before to halfway to the next.
            let band = if !single { RectF::new(rect.x, y, rect.w, geo::LINE) } else { rect };
            let from = self.hits.len();
            for (k, (b, x)) in visible.iter().enumerate() {
                let left = if k == 0 { band.x } else { inner.x + (visible[k - 1].1 + x) / 2.0 };
                let right = if k + 1 == visible.len() { band.x + band.w } else { inner.x + (x + visible[k + 1].1) / 2.0 };
                self.hits.push(Hit { rect: RectF::new(left, band.y, right - left, band.h), action: action(from_shown(*b)) });
            }
            first_hits.get_or_insert(from..self.hits.len());
            last_hits = Some(from..self.hits.len());
        }
        if !single {
            let (top, bottom) = (rect.y, rect.y + rect.h);
            for h in first_hits.map_or(&mut [][..], |r| &mut self.hits[r]) {
                h.rect.h += (h.rect.y - top).max(0.0);
                h.rect.y = h.rect.y.min(top);
            }
            for h in last_hits.map_or(&mut [][..], |r| &mut self.hits[r]) {
                h.rect.h = h.rect.h.max(bottom - h.rect.y);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn ctx<'a, 'b>(inp: &'a ShellInput<'b>) -> Ctx<'a, 'b> {
        Ctx::new(inp)
    }

    fn at(i: usize) -> Action {
        Action::SwitchWorkspace(i)
    }

    #[test]
    fn a_field_of_three_lines_with_one_takes_a_click_anywhere_in_it() {
        // An empty field took a click on all of it, one with a line of text
        // only on that line.
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = ctx(&inp);
        let rect = RectF::new(0.0, 0.0, 300.0, geo::height(3));
        let v = FieldView { text: "abc", caret: 3, anchor: 3, focused: true, masked: false, placeholder: "" };
        c.field("m", rect, &v, 3, &at, &mut Mono);
        for (x, y) in [(150.0, rect.h - 2.0), (150.0, geo::height(2)), (150.0, 1.0), (2.0, rect.h - 2.0)] {
            assert!(c.hits.iter().any(|h| h.rect.contains((x, y))), "a click at {x},{y} of the field does nothing");
        }
        let low = c.hits.iter().find(|h| h.rect.contains((299.0, rect.h - 2.0))).unwrap();
        assert_eq!(low.action, at(3), "below the text the caret goes to the end of the last line");
    }

    #[test]
    fn a_caret_stands_only_between_letters_a_reader_sees() {
        let st = TextStyle { size: 13.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let text = "a👍🏽й\u{306}b";
        let lines = lay(text, 1000.0, &st, false, &mut Mono);
        let stops: Vec<usize> = lines[0].stops.iter().map(|(b, _)| *b).collect();
        let thumb = "a👍🏽".len();
        assert_eq!(stops, [0, 1, thumb, thumb + "й\u{306}".len(), text.len()], "no stop inside the emoji or the letter");
    }

    /// A measure that kerns: every letter is 10 wide, a pair in one line 1 less.
    struct Kerned;
    impl Measure for Kerned {
        fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 {
            let n = text.chars().count() as f32;
            (n * 10.0 - (n - 1.0).max(0.0)).max(0.0)
        }
    }

    /// #1039: the caret is where the line's own shaping has the letter.
    #[test]
    fn the_caret_follows_the_line_as_it_is_shaped_not_the_sum_of_its_letters() {
        let st = TextStyle { size: 13.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let text = "AVATAR";
        let one = &lay(text, 1000.0, &st, false, &mut Kerned)[0];
        assert_eq!(one.stops.last(), Some(&(6, Kerned.text_width(text, &st))), "the end of the text, not 60: {:?}", one.stops);
        // Wrapped, each line's letters are as wide as in its paragraph, and a break takes no width.
        let two = lay("AVA\nTAR", 1000.0, &st, true, &mut Kerned);
        assert_eq!(two.len(), 2);
        assert_eq!((two[0].stops.last(), two[1].stops.last()), (Some(&(3, 28.0)), Some(&(7, 28.0))), "{:?} {:?}", two[0].stops, two[1].stops);
        // A break that is no letter of its own: measured as before, nothing lost.
        let odd = lay("A\r\nB", 1000.0, &st, true, &mut Kerned);
        assert_eq!(odd.iter().map(|l| l.stops.len()).sum::<usize>(), 4);
    }

    #[test]
    fn a_masked_field_shows_a_dot_per_letter() {
        let v = FieldView { text: "👍🏽й", placeholder: "", focused: true, caret: 0, anchor: 0, masked: true };
        let (dots, to, back) = shown(&v);
        assert_eq!(dots.chars().count(), 2);
        assert_eq!(to("👍🏽".len()), '•'.len_utf8());
        assert_eq!(back('•'.len_utf8()), "👍🏽".len());
    }

    fn caret_x(c: &Ctx, id: &str) -> Option<f32> {
        c.prims.iter().find_map(|p| match p {
            Prim::Plate { id: pid, rect, .. } if pid == &format!("{id}-caret") => Some(rect.x),
            _ => None,
        })
    }

    #[test]
    fn a_press_puts_the_caret_at_the_nearest_boundary() {
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = ctx(&inp);
        let v = FieldView { text: "Привет", caret: 6, anchor: 6, focused: true, ..Default::default() };
        let r = c.field("f", RectF::new(10.0, 10.0, 300.0, geo::H), &v, 1, &at, &mut Mono);
        let bytes: Vec<usize> = c.hits.iter().map(|h| match h.action { Action::SwitchWorkspace(b) => b, _ => usize::MAX }).collect();
        assert_eq!(bytes, [0, 2, 4, 6, 8, 10, 12], "a boundary per letter, in bytes");
        assert_eq!(c.hits[0].rect.x, r.x, "the first reaches the field's edge");
        let last = c.hits.last().unwrap().rect;
        assert_eq!(last.x + last.w, r.x + r.w, "the last too");
        assert!(c.hits.windows(2).all(|w| (w[0].rect.x + w[0].rect.w - w[1].rect.x).abs() < 0.01), "no gaps between them");
        assert!(caret_x(&c, "f").is_some_and(|x| x > r.x + geo::PAD), "the caret after the text");
        assert!(c.prims.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("f-ring"))), "focused: ringed");
    }

    #[test]
    fn a_key_shows_dots_and_its_caret_maps_back_to_bytes() {
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = ctx(&inp);
        let v = FieldView { text: "sk-abc", caret: 3, anchor: 3, masked: true, ..Default::default() };
        c.field("k", RectF::new(0.0, 0.0, 300.0, geo::H), &v, 1, &at, &mut Mono);
        assert!(texts_of(&c).iter().all(|t| !t.contains("sk")), "never the key itself");
        assert!(texts_of(&c).contains(&"••••••".to_string()));
        let bytes: Vec<usize> = c.hits.iter().map(|h| match h.action { Action::SwitchWorkspace(b) => b, _ => 99 }).collect();
        assert_eq!(bytes, [0, 1, 2, 3, 4, 5, 6]);
    }

    fn texts_of(c: &Ctx) -> Vec<String> {
        c.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect()
    }

    #[test]
    fn a_long_line_scrolls_to_its_caret_and_more_lines_wrap() {
        let t = theme();
        let inp = input(&t, &[]);
        let long = "слово ".repeat(40);
        let mut c = ctx(&inp);
        let v = FieldView { text: &long, caret: long.len(), anchor: long.len(), focused: true, ..Default::default() };
        let r = c.field("l", RectF::new(0.0, 0.0, 200.0, geo::H), &v, 1, &at, &mut Mono);
        let x = caret_x(&c, "l").expect("the caret is in view");
        assert!(x <= r.x + r.w - geo::PAD + 1.0, "{x}");
        assert!(c.prims.iter().all(|p| !matches!(p, Prim::Text { pos, .. } if pos.0 < r.x)), "nothing starts outside");

        let mut c = ctx(&inp);
        let v = FieldView { text: &long, caret: 0, anchor: 0, ..Default::default() };
        let r = c.field("m", RectF::new(0.0, 0.0, 200.0, geo::height(3)), &v, 3, &at, &mut Mono);
        let lines = texts_of(&c);
        assert_eq!(lines.len(), 3, "three lines shown: {lines:?}");
        assert!(lines.iter().all(|l| Mono.text_width(l, &c.ts(geo::TEXT, 400, c.text_color())) <= r.w - 2.0 * geo::PAD + 0.5), "{lines:?}");
        assert!(lines[0].starts_with("слово") && lines[1].starts_with("слово"), "wrapped at words: {lines:?}");
    }

    #[test]
    fn a_growing_field_grows_to_its_most_then_shows_from_the_line_asked() {
        let t = theme();
        let text: String = (0..30).map(|i| format!("строка {i}\n")).collect();
        let v = FieldView { text: &text, caret: text.len(), anchor: text.len(), focused: true, ..Default::default() };
        let inp = input(&t, &[]);
        let mut c = ctx(&inp);
        let r = c.field_sized("g", RectF::new(0.0, 0.0, 400.0, geo::height(5)), &v, (5, 16), &at, &mut Mono);
        assert_eq!(r.h, geo::height(16), "grown to sixteen lines, no further");
        let laid = c.fields[0].clone();
        assert_eq!((laid.shown, laid.lines.len()), (16, 31), "every line recorded, sixteen shown");
        assert_eq!(laid.first, 31 - 16, "the caret at the end is shown");
        assert_eq!(texts_of(&c).len(), 16);
        assert_eq!(laid.action, at(0), "whose field it is");

        let short = FieldView { text: "одна строка", ..Default::default() };
        let mut c = ctx(&inp);
        let r = c.field_sized("s", RectF::new(0.0, 0.0, 400.0, geo::height(5)), &short, (5, 16), &at, &mut Mono);
        assert_eq!(r.h, geo::height(5), "short text: the least height");

        let tops = [("g".to_string(), FieldTop { top: 3, follow: false })];
        let inp = ShellInput { field_tops: &tops, ..input(&t, &[]) };
        let mut c = ctx(&inp);
        c.field_sized("g", RectF::new(0.0, 0.0, 400.0, geo::height(5)), &v, (5, 16), &at, &mut Mono);
        assert_eq!(c.fields[0].first, 3, "scrolled by the wheel: the caret may be out of view");
        assert!(texts_of(&c)[0].starts_with("строка 3"), "{:?}", texts_of(&c));
    }

    #[test]
    fn a_placeholder_reads_on_the_dark_field() {
        let t = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let p = t.palette(Mode::Dark);
        // The search field of Settings' sidebar in the dark theme, as drawn (900×500).
        let field = Color::rgba(85.0 / 255.0, 90.0 / 255.0, 140.0 / 255.0, 1.0);
        let shown = |c: Color| field.mix(Color::rgba(c.r, c.g, c.b, 1.0), c.a);
        let old = shown(p.text_secondary.with_alpha(0.8)).contrast(field);
        let new = shown(placeholder_color(p.text, p.text_secondary, true)).contrast(field);
        assert!(old < 2.5 && new >= 3.3, "{old} → {new}");
        assert!(new < shown(p.text).contrast(field), "still apart from typed text");
    }

    #[test]
    fn an_empty_field_shows_its_placeholder_and_a_selection_is_shaded() {
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = ctx(&inp);
        c.field("e", RectF::new(0.0, 0.0, 300.0, geo::H), &FieldView { placeholder: "Вставьте ключ", ..Default::default() }, 1, &at, &mut Mono);
        assert_eq!(texts_of(&c), ["Вставьте ключ"]);
        assert_eq!(c.hits.len(), 1);
        let mut c = ctx(&inp);
        c.field("s", RectF::new(0.0, 0.0, 300.0, geo::H), &FieldView { text: "один два", caret: 8, anchor: 0, focused: true, ..Default::default() }, 1, &at, &mut Mono);
        assert!(c.prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("s-sel"))));
    }
}
