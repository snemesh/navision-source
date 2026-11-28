// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Styled text set into lines: an [`Inline`]'s runs wrapped to a width
//! across their boundaries (greedy by words, short inline code kept whole,
//! words too long for a line split), each line keeping its plain text and
//! where every run starts; and such a line drawn — text runs, inline code
//! on its tinted plate, links in the accent (underlined under the
//! pointer), strikethrough, status emoji as icons ([`super::glyph`]).

use super::super::{BrainAction, B};
use crate::select::{Join, Line, LineKey};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::markdown::{Inline, Link, Style};
use super::glyph::{self, Glyph};
use nova_paint::{PlateStyle, TextStyle};

/// Room on each side of inline code, inside its plate.
pub(super) const CODE_PAD: f32 = 4.0;
/// Inline code up to this many letters does not break across lines.
const KEEP_CODE: usize = 32;

/// A run of a laid line: bytes `start..end` of its text, where its text
/// starts (from the line's x) and how wide it is.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Run {
    pub start: usize,
    pub end: usize,
    pub style: TextStyle,
    pub x: f32,
    pub w: f32,
    pub code: bool,
    pub strike: bool,
    pub link: Option<Link>,
    /// A status emoji drawn as an icon ([`super::glyph`]).
    pub glyph: Option<Glyph>,
}

/// A line of text as laid out: its plain text and runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Text {
    pub text: String,
    pub runs: Vec<Run>,
    /// Where the line starts, from the block's left.
    pub x: f32,
    pub key: LineKey,
    pub join: Join,
    pub pre: String,
}

impl Text {
    /// The line as the selection sees it, drawn from `x0` in a row at `y`.
    pub fn line(&self, x0: f32, y: f32, h: f32) -> Line {
        let style = self.runs.first().map_or(TextStyle { size: 14.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false }, |r| r.style);
        let runs = if self.runs.len() > 1 || self.runs.first().is_some_and(|r| r.x != 0.0) { self.runs.iter().map(|r| (r.start, r.style, r.x)).collect() } else { Vec::new() };
        Line { key: self.key, x: x0 + self.x, y, h, text: self.text.as_str().into(), style, join: self.join, runs, pre: self.pre.clone() }
    }

    pub fn width(&self) -> f32 {
        self.runs.last().map_or(0.0, |r| r.x + r.w + if r.code { CODE_PAD } else { 0.0 })
    }
}

/// How the runs of an inline look: the text style of a run's [`Style`].
pub(super) type Look<'a> = &'a dyn Fn(Style, bool) -> TextStyle;

/// The bytes of `inline` per line at `max` px: (start, end) without the
/// spaces a line breaks at; `\n` always breaks.
pub(super) fn breaks(inline: &Inline, max: f32, look: Look, m: &mut dyn Measure) -> Vec<(usize, usize)> {
    let text = inline.text.as_str();
    let mut out = Vec::new();
    let mut para = 0;
    for piece in text.split('\n') {
        let end = para + piece.len();
        lines_of(inline, para, end, max, look, m, &mut out);
        para = end + 1;
    }
    out
}

/// Lines of the paragraph line `a..z` (no `\n` in it).
fn lines_of(inline: &Inline, a: usize, z: usize, max: f32, look: Look, m: &mut dyn Measure, out: &mut Vec<(usize, usize)>) {
    let text = inline.text.as_str();
    if a == z {
        out.push((a, z));
        return;
    }
    let mut line = a;
    let mut w = 0.0;
    for (ws, we) in words(inline, a, z) {
        let word_end = ws + text[ws..we].trim_end_matches(' ').len();
        let ww = width(inline, ws, word_end, look, m);
        if w > 0.0 && w + ww > max {
            out.push((line, trim(text, line, ws)));
            line = ws;
            w = 0.0;
        }
        let mut at = ws;
        // A word wider than a line: split after a hyphen or a slash that
        // fits, else by letters.
        while w == 0.0 && at < word_end && width(inline, at, word_end, look, m) > max {
            let cut = soft(text, at, fit(inline, at, word_end, max, look, m));
            out.push((at, cut));
            at = cut;
            line = at;
        }
        w += width(inline, at, we, look, m);
    }
    out.push((line, trim(text, line, z)));
}

/// The words of `a..z` (no `\n` in it), each with the spaces after it: a
/// line may start after spaces, but not inside short inline code.
fn words(inline: &Inline, a: usize, z: usize) -> Vec<(usize, usize)> {
    let text = inline.text.as_str();
    let kept: Vec<(usize, usize)> = inline.spans.iter().filter(|s| s.style.code && text[s.start..s.end].chars().count() <= KEEP_CODE).map(|s| (s.start, s.end)).collect();
    let mut words = Vec::new();
    let mut start = a;
    let mut prev_space = false;
    for (i, c) in text[a..z].char_indices().map(|(i, c)| (a + i, c)) {
        let space = c == ' ';
        if prev_space && !space && i > start && !kept.iter().any(|(s, e)| *s < i && i < *e) {
            words.push((start, i));
            start = i;
        }
        prev_space = space;
    }
    words.push((start, z));
    words
}

/// How wide the widest word of `inline` is.
pub(super) fn widest_word(inline: &Inline, look: Look, m: &mut dyn Measure) -> f32 {
    let text = inline.text.as_str();
    let mut widest: f32 = 0.0;
    let mut para = 0;
    for piece in text.split('\n') {
        let end = para + piece.len();
        if para < end {
            for (ws, we) in words(inline, para, end) {
                let word_end = ws + text[ws..we].trim_end_matches(' ').len();
                // Its parts between hyphens and slashes: it may break there.
                let mut a = ws;
                for (i, c) in text[ws..word_end].char_indices() {
                    if SOFT.contains(&c) && ws + i + 1 < word_end {
                        widest = widest.max(width(inline, a, ws + i + 1, look, m));
                        a = ws + i + 1;
                    }
                }
                widest = widest.max(width(inline, a, word_end, look, m));
            }
        }
        para = end + 1;
    }
    widest
}

/// Where a long word may break without splitting letters: after these.
const SOFT: [char; 4] = ['-', '/', '_', '.'];

/// `cut` (the end of what fits of a word from `a`) moved back to just
/// after a hyphen or a slash past its first third, when there is one.
fn soft(text: &str, a: usize, cut: usize) -> usize {
    let piece = &text[a..cut];
    match piece.rfind(SOFT) {
        Some(i) if i + 1 < piece.len() && (i + 1) * 3 >= piece.len() => a + i + 1,
        _ => cut,
    }
}

fn trim(text: &str, a: usize, z: usize) -> usize {
    a + text[a..z].trim_end_matches(' ').len()
}

/// The end of the longest start of `a..z` that fits `max`, one letter at least.
fn fit(inline: &Inline, a: usize, z: usize, max: f32, look: Look, m: &mut dyn Measure) -> usize {
    let text = inline.text.as_str();
    let bounds: Vec<usize> = text[a..z].char_indices().map(|(i, _)| a + i).skip(1).chain(std::iter::once(z)).collect();
    let (mut lo, mut hi) = (0, bounds.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(inline, a, bounds[mid], look, m) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    bounds[lo]
}

/// How wide bytes `a..z` of `inline` are, piece by piece of its runs
/// (inline code with its padding).
fn width(inline: &Inline, a: usize, z: usize, look: Look, m: &mut dyn Measure) -> f32 {
    let mut w = 0.0;
    for s in &inline.spans {
        let (p, q) = (s.start.max(a), s.end.min(z));
        if p < q {
            let style = look(s.style, s.link.is_some());
            let pieces = if s.style.code { vec![(p, q, None)] } else { glyph::pieces(&inline.text, p, q) };
            for (i, j, g) in pieces {
                w += if g.is_some() { glyph::width(style.size) } else { m.text_width(&inline.text[i..j], &style) };
            }
            w += if s.style.code { 2.0 * CODE_PAD } else { 0.0 };
        }
    }
    w
}

/// Bytes `a..z` of `inline` as a line: its text and runs.
pub(super) fn line(inline: &Inline, (a, z): (usize, usize), look: Look, m: &mut dyn Measure) -> (String, Vec<Run>) {
    let mut runs = Vec::new();
    let mut x = 0.0;
    for s in &inline.spans {
        let (p, q) = (s.start.max(a), s.end.min(z));
        if p >= q {
            continue;
        }
        let style = look(s.style, s.link.is_some());
        if s.style.code {
            x += CODE_PAD;
        }
        // Inline code shows what was written: its marks stay letters.
        let pieces = if s.style.code { vec![(p, q, None)] } else { glyph::pieces(&inline.text, p, q) };
        for (i, j, g) in pieces {
            let w = if g.is_some() { glyph::width(style.size) } else { m.text_width(&inline.text[i..j], &style) };
            runs.push(Run { start: i - a, end: j - a, style, x, w, code: s.style.code, strike: s.style.strike, link: s.link.clone(), glyph: g });
            x += w;
        }
        x += if s.style.code { CODE_PAD } else { 0.0 };
    }
    (inline.text[a..z].to_string(), runs)
}

/// `inline` wrapped at `max` into [`Text`] lines from `x`, keys from
/// `keys`; the first joins the text before by `first`, the rest by a space
/// or a line break as they broke.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
pub(super) fn lines(inline: &Inline, x: f32, max: f32, look: Look, first: Join, pre: &str, keys: &mut dyn FnMut() -> LineKey, m: &mut dyn Measure) -> Vec<Text> {
    let ranges = breaks(inline, max, look, m);
    let mut out = Vec::with_capacity(ranges.len());
    let mut prev_end = 0;
    for (k, r) in ranges.into_iter().enumerate() {
        let gap = &inline.text[prev_end.min(r.0)..r.0];
        let join = match k {
            0 => first,
            _ if gap.contains('\n') => Join::Break,
            _ if gap.is_empty() => Join::Glue,
            _ => Join::Space,
        };
        prev_end = r.1;
        let (text, runs) = line(inline, r, look, m);
        out.push(Text { text, runs, x, key: keys(), join, pre: if k == 0 { pre.to_string() } else { String::new() } });
    }
    out
}

/// Draw `t` in a row `r` (x is the block's left); `hover`: where the
/// pointer is, for a link's underline.
pub(super) fn draw(b: &mut B, t: &Text, r: RectF, hover: Option<(f32, f32)>) {
    let x0 = r.x + t.x;
    for run in &t.runs {
        let piece = t.text.get(run.start..run.end).unwrap_or_default();
        let ty = r.y + (r.h - run.style.size * 1.3) / 2.0;
        if let Some(g) = run.glyph {
            glyph::draw(b, g, run.style.size, x0 + run.x, r.y, r.h);
            continue;
        }
        if run.code {
            let tint = if b.dark { nova_theme::Color::WHITE.with_alpha(0.09) } else { b.p.text.with_alpha(0.06) };
            let plate = RectF::new(x0 + run.x - CODE_PAD + 0.5, r.y + (r.h - run.style.size * 1.55) / 2.0, run.w + 2.0 * CODE_PAD - 1.0, run.style.size * 1.55);
            b.plate("md-code", plate, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(5.0, tint, tint) });
        }
        b.text((x0 + run.x, ty), piece, run.style);
        let base = ty + run.style.size * 1.08;
        if run.strike {
            let c = run.style.color.with_alpha(0.75);
            b.plate("md-strike", RectF::new(x0 + run.x, ty + run.style.size * 0.72, run.w, 1.0), PlateStyle::fill(0.0, c, c));
        }
        if let Some(link) = &run.link {
            let area = RectF::new(x0 + run.x - if run.code { CODE_PAD } else { 0.0 }, r.y, run.w + if run.code { 2.0 * CODE_PAD } else { 0.0 }, r.h);
            let over = hover.is_some_and(|(px, py)| px >= area.x && px < area.x + area.w && py >= area.y && py < area.y + area.h);
            let c = run.style.color.with_alpha(if over { 0.9 } else { 0.28 });
            b.plate("md-link", RectF::new(x0 + run.x, base + 1.0, run.w, 1.0), PlateStyle::fill(0.0, c, c));
            b.hit(area, BrainAction::OpenLink(link.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::markdown::parse;
    use nova_theme::Color;

    /// Letters 10 px wide; bold and code ones 12.
    struct M;
    impl Measure for M {
        fn text_width(&mut self, text: &str, st: &TextStyle) -> f32 {
            text.chars().count() as f32 * if st.weight > 500 || st.mono { 12.0 } else { 10.0 }
        }
    }

    fn look(s: Style, _link: bool) -> TextStyle {
        TextStyle { size: 14.0, weight: if s.bold { 600 } else { 400 }, color: Color::WHITE, mono: s.code, read: 0, tracking: 0.0, italic: s.italic }
    }

    fn inline(md: &str) -> Inline {
        match parse(md).blocks.into_iter().next() {
            Some(nova_brain::markdown::Block::Para(p)) => p,
            other => panic!("{other:?}"),
        }
    }

    fn texts(i: &Inline, max: f32) -> Vec<String> {
        breaks(i, max, &look, &mut M).into_iter().map(|(a, z)| i.text[a..z].to_string()).collect()
    }

    #[test]
    fn lines_wrap_across_runs_by_their_own_widths() {
        // «aaaa **bbbb** cccc»: 40 + 10 + 48 + 10 + 40.
        let i = inline("aaaa **bbbb** cccc");
        assert_eq!(texts(&i, 110.0), ["aaaa bbbb", "cccc"], "the bold word is wider than plain letters");
        assert_eq!(texts(&i, 147.0), ["aaaa bbbb", "cccc"]);
        assert_eq!(texts(&i, 148.0), ["aaaa bbbb cccc"]);
        let (text, runs) = line(&i, (0, 9), &look, &mut M);
        assert_eq!(text, "aaaa bbbb");
        assert_eq!(runs.iter().map(|r| (r.start, r.end, r.x, r.w)).collect::<Vec<_>>(), [(0, 5, 0.0, 50.0), (5, 9, 50.0, 48.0)]);
    }

    #[test]
    fn short_inline_code_stays_whole_and_long_words_split() {
        let i = inline("run `cargo test -p x` now");
        // The code is 18 letters: 216 + 8 of padding; it moves whole.
        assert_eq!(texts(&i, 200.0), ["run", "cargo test -p x", "now"]);
        let (_, runs) = line(&i, (4, 19), &look, &mut M);
        assert_eq!((runs[0].x, runs[0].w, runs[0].code), (CODE_PAD, 180.0, true), "the text starts inside its plate");
        let long = inline("/very/long/path/without/spaces/at/all");
        let parts = texts(&long, 100.0);
        assert!(parts.iter().all(|p| p.chars().count() <= 10) && parts.concat() == long.text, "{parts:?}");
        assert_eq!(parts[0], "/very/", "after a slash rather than inside a word");
        let hyphen = inline("agno-playground");
        assert_eq!(texts(&hyphen, 120.0), ["agno-", "playground"]);
        assert_eq!(widest_word(&hyphen, &look, &mut M), 100.0, "its widest part");
    }

    #[test]
    fn breaks_of_the_source_stay_and_joins_say_how_lines_broke() {
        let i = inline("один два\nтри");
        let mut n = 0;
        let mut keys = || {
            n += 1;
            (1, n - 1)
        };
        let ls = lines(&i, 16.0, 40.0, &look, Join::Para, "- ", &mut keys, &mut M);
        let got: Vec<(&str, Join, &str, f32)> = ls.iter().map(|t| (t.text.as_str(), t.join, t.pre.as_str(), t.x)).collect();
        assert_eq!(got, [("один", Join::Para, "- ", 16.0), ("два", Join::Space, "", 16.0), ("три", Join::Break, "", 16.0)]);
        let sel = ls[0].line(100.0, 5.0, 22.0);
        assert_eq!((sel.x, &*sel.text, sel.pre.as_str()), (116.0, "один", "- "));
    }

    #[test]
    fn a_line_draws_runs_code_plates_and_link_hits() {
        let theme = nova_theme::Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(nova_theme::Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
        let i = inline("см. `/etc/hosts` и ~~старое~~");
        let mut keys = || (1, 0);
        let t = &lines(&i, 0.0, 900.0, &look, Join::Para, "", &mut keys, &mut M)[0];
        draw(&mut b, t, RectF::new(10.0, 0.0, 900.0, 22.0), Some((10.0 + 50.0, 10.0)));
        assert!(out.iter().any(|p| matches!(p, nova_paint::Prim::Plate { id, .. } if id.starts_with("b-md-code"))));
        assert!(out.iter().any(|p| matches!(p, nova_paint::Prim::Plate { id, .. } if id.starts_with("b-md-strike"))));
        assert!(hits.iter().any(|h| matches!(&h.action, BrainAction::OpenLink(Link::Path { path, .. }) if path == "/etc/hosts")), "the path in code opens");
    }

    #[test]
    fn a_status_emoji_is_an_icon_run_and_inline_code_keeps_it_a_letter() {
        let i = inline("✅ ok `❌`");
        let (_, runs) = line(&i, (0, i.text.len()), &look, &mut M);
        let got: Vec<(f32, f32, Option<Glyph>)> = runs.iter().map(|r| (r.x, r.w, r.glyph)).collect();
        let side = glyph::width(14.0);
        assert_eq!(got[0], (0.0, side, Some(Glyph::Yes)));
        assert_eq!((got[1].0, got[1].2), (side, None), "the text goes on after the icon");
        assert!(runs.last().is_some_and(|r| r.code && r.glyph.is_none()), "{runs:?}");
        let theme = nova_theme::Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let mut b = B { out: &mut out, hits: &mut hits, p: theme.palette(nova_theme::Mode::Light), theme: &theme, dark: false, ids: nova_paint::Ids::new("b"), pressed: &[], thumbs: None, rich: None, hover: None, menu_hover: None, pulse: 0.0, clip: None, scrolled: Vec::new(), said: Vec::new(), read: Default::default() };
        let mut keys = || (1, 0);
        let t = &lines(&i, 0.0, 900.0, &look, Join::Para, "", &mut keys, &mut M)[0];
        draw(&mut b, t, RectF::new(0.0, 0.0, 900.0, 22.0), None);
        assert!(out.iter().any(|p| matches!(p, nova_paint::Prim::Icon { icon: nova_paint::Icon::Check, .. })));
        assert!(!out.iter().any(|p| matches!(p, nova_paint::Prim::Text { text, .. } if text.contains('✅'))), "no letter for it");
    }
}
