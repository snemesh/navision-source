// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The text of the document shown: line numbers in the gutter (the
//! caret's line brighter), the caret's line softly lit, the selection in
//! the accent, the rows coloured by the highlighter, the caret, what the
//! input method composes, and a scroll bar when the text is taller than
//! the window. Only rows wholly inside the area are drawn: the body has no
//! clipping, and nothing may run under the tab strip or the footer.

use super::{g, Act, D};
use crate::hl::runs_on;
use crate::view::{Tab, PAD};
use crate::wrap::{Glyphs, Wrap};
use nova_anim::RectF;
use nova_paint::Prim;
use nova_app::Measure;
use nova_syntax::{paint, Ink as Role, Kind};
use nova_paint::TextStyle;
use nova_theme::Color;

/// How the text is drawn this frame.
pub(super) struct Ink<'a> {
    pub font: f32,
    /// The caret shows (the window has the keys and nothing is over it).
    pub caret: bool,
    pub preedit: &'a str,
    /// What the find bar found, in order, and which of them is selected.
    pub matches: &'a [std::ops::Range<usize>],
    pub current: Option<usize>,
}

/// The line height for a font size (the kit's 12.5/21).
pub fn line_height(font: f32) -> f32 {
    (font * 1.68).round()
}

/// Draws `tab`'s text in `area`; returns the caret's rect when it shows.
pub(super) fn text(d: &mut D, tab: &mut Tab, glyphs: &mut Glyphs, area: RectF, ink: Ink, m: &mut dyn Measure) -> Option<RectF> {
    let st = d.mono(ink.font, d.ink());
    glyphs.set_advance(m.text_width("MMMMMMMMMM", &st) / 10.0);
    let adv = glyphs.advance();
    let (doc, view) = (&tab.doc, &mut tab.view);
    let buf = &doc.buf;
    let text = buf.rope();
    view.area = area;
    view.line_h = line_height(ink.font);
    // The gutter as wide as the last line's number needs (the text knows
    // how many lines it has: the rows of a big one may be on their way).
    let digits = buf.lines().max(1).to_string().len() as f32;
    let gutter = (digits * adv + 18.0).max(g::GUTTER - g::GUTTER_GAP);
    view.text_x = area.x + gutter + g::GUTTER_GAP;
    view.width = (area.x + area.w - view.text_x - g::RIGHT).max(adv * 12.0);
    view.ensure(buf, glyphs);
    // Letters not measured yet: measured now, and the text laid out again
    // if they are not as wide as assumed.
    let mut relaid = false;
    for _ in 0..2 {
        if view.follow {
            view.show_row(view.wrap.row_of(buf.caret()));
        }
        view.scroll = view.scroll.clamp(0.0, view.max_scroll());
        let changed = learn(glyphs, &view.wrap, text, rows_shown(view), &st, m);
        if !changed || relaid {
            break;
        }
        view.ensure(buf, glyphs);
        relaid = true;
    }
    view.follow = false;
    let caret = buf.caret();
    let sel = buf.selection();
    // The bracket at the caret and its pair, shown when nothing is selected.
    let pair = if sel.is_none() && ink.caret { view.pair(buf, caret) } else { None };
    let laid = view.wrap.laid(text, glyphs);
    let caret_row = view.wrap.row_of(caret);
    let caret_line = view.wrap.line_of_row(caret_row);
    let runs = view.runs.as_ref().map(|(_, h)| h.clone());
    let lh = view.line_h;
    let split = gutter + g::GUTTER_GAP * 0.5;
    d.hit(RectF::new(area.x, area.y, split, area.h), Act::Gutter);
    d.hit(RectF::new(area.x + split, area.y, area.w - split, area.h), Act::Text);
    let num = TextStyle { size: (ink.font - 1.0).max(8.0), ..d.mono(ink.font, d.ink2()) };
    let mut caret_rect = None;
    // Rows the area's edges cut through are drawn cut.
    d.out.push(Prim::Clip(Some(area)));
    let first = d.out.len() as u32;
    if sel.is_none() {
        current_line(d, view, caret_line, area);
    }
    for n in rows_shown(view) {
        let y = view.row_y(n);
        let range = view.wrap.range(n);
        let hang = view.wrap.hang(n);
        let ln = view.wrap.line_of_row(n);
        let x0 = view.text_x + hang;
        if let Some(s) = sel.as_ref().filter(|s| s.start <= range.end && s.end >= range.start) {
            let a = laid.x_in(n, s.start.max(range.start));
            let mut b = laid.x_in(n, s.end.min(range.end));
            // A selected line break shows as a little more past the line's end.
            if s.end > range.end && range.end < text.len_bytes() && text.byte(range.end) == b'\n' {
                b += adv * 0.6;
            }
            if b > a {
                let c = d.acc().with_alpha(if d.dark { 0.38 } else { 0.24 });
                d.fill("sel", RectF::new(x0 + a, y, b - a, lh), 2.0, c);
            }
        }
        let first = ink.matches.partition_point(|m| m.end <= range.start);
        for (i, mt) in ink.matches.iter().enumerate().skip(first).take_while(|(_, mt)| mt.start < range.end.max(range.start + 1)) {
            let a = laid.x_in(n, mt.start.max(range.start));
            let b = laid.x_in(n, mt.end.min(range.end)).max(a + 2.0);
            let warm = d.theme.accent.warning;
            let c = warm.with_alpha(if Some(i) == ink.current { 0.55 } else if d.dark { 0.28 } else { 0.24 });
            d.fill("match", RectF::new(x0 + a, y + 1.0, b - a, lh - 2.0), 3.0, c);
        }
        for p in pair.iter().flat_map(|&(a, b)| [a, b]).filter(|p| range.contains(p)) {
            let c = d.ink().with_alpha(if d.dark { 0.16 } else { 0.11 });
            d.fill("pair", RectF::new(x0 + laid.x_in(n, p) - 0.5, y + 2.0, adv + 1.0, lh - 4.0), 3.0, c);
        }
        if let Some(l) = view.wrap.line_number(n) {
            let label = (l + 1).to_string();
            let color = if l == caret_line { d.ink2() } else { d.ink2().with_alpha(0.5) };
            let w = m.text_width(&label, &num);
            d.line(area.x + gutter - w, y, lh, label, TextStyle { color, ..num });
        }
        let line_start = buf.line_start(ln);
        let row = buf.slice(range.start..range.end);
        let line_runs = runs.as_ref().and_then(|h| h.line(ln));
        for (a, z, kind) in runs_on(line_runs, &row, range.start - line_start) {
            let (a, z) = (line_start + a, line_start + z);
            let piece = laid.shown(n, a, z);
            if piece.trim().is_empty() {
                continue;
            }
            let ink = colour(d, kind);
            d.line(x0 + laid.x_in(n, a), y, lh, piece, TextStyle { color: ink.color, italic: ink.italic, weight: ink.weight, ..st });
        }
        if n == caret_row && ink.caret {
            let x = x0 + laid.x_in(n, caret);
            let r = RectF::new(x - 0.75, y + 2.0, 1.5, lh - 4.0);
            if ink.preedit.is_empty() {
                let c = d.acc();
                d.fill("caret", r, 0.75, c);
            } else {
                preedit(d, x, y, lh, ink.preedit, &st, m);
            }
            caret_rect = Some(r);
        }
    }
    view.rows = Some((first, d.out.len() as u32));
    d.out.push(Prim::Clip(None));
    view.caret = caret_rect;
    scrollbar(d, view, area);
    caret_rect
}

/// The caret's line lit under the text: one band over all its rows on
/// screen. A band per row met its neighbour at a fractional pixel and left
/// a seam every other row of a wrapped line (#613).
fn current_line(d: &mut D, view: &crate::view::View, line: usize, area: RectF) {
    let mut rows = rows_shown(view).filter(|&n| view.wrap.line_of_row(n) == line);
    let Some(first) = rows.next() else { return };
    let last = rows.next_back().unwrap_or(first);
    let (top, bottom) = (view.row_y(first), view.row_y(last) + view.line_h);
    let c = d.ink().with_alpha(if d.dark { 0.045 } else { 0.035 });
    d.fill("cur", RectF::new(area.x, top, area.w, bottom - top), 0.0, c);
}

/// The rows in the area, those its edges cut through too; while the
/// window's viewer scrolls the text itself, those of its reach
/// ([`nova_app::reach`]) above and below too.
fn rows_shown(view: &crate::view::View) -> std::ops::Range<usize> {
    let lh = view.line_h.max(1.0);
    let reach = nova_app::reach(view.area);
    let (above, below) = (view.area.y - reach.y, reach.y + reach.h - view.area.y - view.area.h);
    let first = ((view.shown() - above - PAD) / lh).floor().max(0.0) as usize;
    let last = ((view.shown() + view.area.h + below - PAD) / lh).ceil().max(0.0) as usize;
    first.min(view.wrap.rows())..last.min(view.wrap.rows())
}

/// Measure the letters of `rows` the widths do not know; true when one is
/// not as wide as it was assumed.
fn learn(glyphs: &mut Glyphs, wrap: &Wrap, text: &nova_text::Rope, rows: std::ops::Range<usize>, st: &TextStyle, m: &mut dyn Measure) -> bool {
    let mut changed = false;
    for n in rows {
        let r = wrap.range(n);
        for c in text.byte_slice(r.start.min(text.len_bytes())..r.end.min(text.len_bytes())).chars() {
            if !glyphs.knows(c) {
                let w = m.text_width(c.encode_utf8(&mut [0; 4]), st);
                changed |= glyphs.learn(c, w);
            }
        }
    }
    changed
}

/// How a kind of text is drawn.
struct Look {
    color: Color,
    italic: bool,
    weight: u16,
}

/// How `kind` is drawn: the palette Помощник's code blocks share.
fn colour(d: &D, kind: Kind) -> Look {
    let p = paint(kind);
    let color = match p.ink {
        Role::Text => d.ink(),
        Role::Secondary => d.ink2(),
        Role::Punctuation => d.ink().with_alpha(0.72),
        Role::Success => d.theme.accent.success,
        Role::Danger => d.theme.accent.danger,
        Role::Hex { light, dark } => Color::hex(if d.dark { dark } else { light }),
    };
    Look { color, italic: p.italic, weight: p.weight }
}

/// What the input method composes, at the caret on a soft plate, underlined.
fn preedit(d: &mut D, x: f32, y: f32, lh: f32, text: &str, st: &TextStyle, m: &mut dyn Measure) {
    let w = m.text_width(text, st);
    let bg = if d.dark { Color::rgba(0.12, 0.13, 0.2, 0.96) } else { Color::rgba(1.0, 1.0, 1.0, 0.96) };
    d.fill("pre-bg", RectF::new(x - 2.0, y + 1.0, w + 4.0, lh - 2.0), 4.0, bg);
    d.line(x, y, lh, text, *st);
    let c = d.acc();
    d.fill("pre-line", RectF::new(x, y + lh - 4.0, w, 1.5), 0.75, c);
}

/// A thin thumb at the right while the text is taller than the area.
fn scrollbar(d: &mut D, view: &crate::view::View, area: RectF) {
    let content = view.content_h();
    if content <= area.h {
        return;
    }
    let track = RectF::new(area.x + area.w - 12.0, area.y + 2.0, 12.0, area.h - 4.0);
    let range = view.max_scroll() + area.h;
    let h = (track.h * area.h / range).clamp(28.0, track.h);
    let y = track.y + (track.h - h) * (view.scroll / view.max_scroll().max(1.0));
    let hovered = d.hovered(track);
    let c = d.ink().with_alpha(if hovered { 0.32 } else { 0.18 });
    d.fill("thumb", RectF::new(track.x + if hovered { 3.0 } else { 5.0 }, y, if hovered { 7.0 } else { 4.0 }, h), 3.5, c);
    d.hit(track, Act::Scrollbar);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{frame, tab, texts, Mono};
    use super::super::body;
    use crate::wrap::Glyphs;
    use nova_app::Prim;
    use nova_theme::Mode;

    #[test]
    fn only_the_rows_in_sight_are_drawn_and_the_caret_is_kept_there() {
        let theme = crate::ui::tests::theme();
        let text: String = (1..=500).map(|i| format!("row {i}\n")).collect();
        let mut tabs = vec![tab("/p/long.txt", &text)];
        tabs[0].doc.go_to_line(300);
        tabs[0].view.follow = true;
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut tabs, &mut g, None), (800.0, 400.0), &theme, Mode::Light, &mut Mono);
        let t = texts(&b.prims);
        assert!(t.iter().any(|s| s == "row 300") && t.iter().any(|s| s == "300"), "the line asked for is in sight");
        assert!(!t.iter().any(|s| s == "row 1" || s == "row 500"));
        assert!(t.len() < 60, "a page of rows, not the file: {}", t.len());
        let (area, lh) = (tabs[0].view.area, tabs[0].view.line_h);
        assert!(b.prims.contains(&Prim::Clip(Some(area))), "rows the edges cut through are drawn cut");
        for p in &b.prims {
            if let Prim::Text { pos, text, .. } = p {
                if text.starts_with("row ") {
                    assert!(pos.1 + lh > area.y && pos.1 < area.y + area.h, "{text} at {pos:?} shows");
                }
            }
        }
    }

    #[test]
    fn a_wrapped_current_line_is_lit_by_one_band() {
        let theme = crate::ui::tests::theme();
        let mut tabs = vec![tab("/p/wrap.txt", &"word ".repeat(2000))];
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut tabs, &mut g, None), (800.0, 400.0), &theme, Mode::Light, &mut Mono);
        let v = &tabs[0].view;
        assert!(v.wrap.rows() > 20, "the line wraps: {} rows", v.wrap.rows());
        let bands: Vec<_> = b.prims.iter().filter_map(|p| match p { Prim::Plate { id, rect, .. } if id.contains("-cur") => Some(*rect), _ => None }).collect();
        assert_eq!(bands.len(), 1, "one band, no seams between rows (#613): {bands:?}");
        assert!(bands[0].h >= v.area.h - v.line_h, "over every row on screen: {:?} in {:?}", bands[0], v.area);
    }

    #[test]
    fn code_is_coloured_once_highlighted() {
        let theme = crate::ui::tests::theme();
        let mut tabs = vec![tab("/p/main.rs", "fn main() {}\n")];
        let job = crate::hl::Job { id: 1, rev: 0, lang: nova_syntax::Lang::Rust, text: tabs[0].doc.buf.snapshot(), mode: crate::hl::Mode::Whole, cancel: Default::default() };
        tabs[0].view.runs = Some((0, crate::hl::Trees::default().run(job).runs.unwrap()));
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut tabs, &mut g, None), (800.0, 400.0), &theme, Mode::Light, &mut Mono);
        let pieces = texts(&b.prims);
        assert!(pieces.iter().any(|s| s == "fn") && pieces.iter().any(|s| s == "main"), "{pieces:?}");
    }

    #[test]
    fn a_selection_and_tabs_are_drawn_as_they_are() {
        let theme = crate::ui::tests::theme();
        let mut tabs = vec![tab("/p/a.txt", "\tone\ntwo")];
        tabs[0].doc.buf.select_all();
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut tabs, &mut g, None), (800.0, 400.0), &theme, Mode::Light, &mut Mono);
        assert!(texts(&b.prims).iter().any(|s| s == "    one"), "a tab to its stop");
        let sel = b.prims.iter().filter(|p| matches!(p, Prim::Plate { id, .. } if id.contains("-sel-"))).count();
        assert_eq!(sel, 2, "both rows");
    }
}
