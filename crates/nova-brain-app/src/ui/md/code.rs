// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Code blocks of an answer: the strip over a block (its language and
//! buttons — «Копировать», a preview, the picture/code toggle), its lines
//! wrapped in monospace, coloured by the highlighter once the worker has
//! done the block (plain until then, and while the block still grows),
//! and the plate under it all. `diff` blocks tint their + and − lines.

use crate::words::ui as w;
use super::super::{BrainAction, B};
use super::inline::{Run, Text};
use super::{Lay, MdRow};
use crate::open::Preview;
use crate::select::{Join, LineKey};
use crate::ui::md::cache::CodeKey;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::highlight::{self, Ink, Kind};
use nova_paint::{Icon, PlateStyle, TextStyle};
use nova_theme::Color;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// The strip over a block.
pub(super) const HEAD: f32 = 30.0;
/// Room under a block's last line, inside its plate.
pub(super) const FOOT: f32 = 8.0;
/// Text inset from the plate's left.
pub(super) const INSET: f32 = 14.0;
/// A line of code (the UI kit's code: 12.5 / 20).
pub(super) const LINE: f32 = 20.0;

/// A block as its lines share it.
#[derive(Debug, PartialEq)]
pub(crate) struct Src {
    pub lang: String,
    pub code: Arc<str>,
    pub hash: u64,
    /// The fence closed: the block is whole and may be highlighted.
    pub closed: bool,
    /// Where each line starts.
    starts: Vec<usize>,
}

impl Src {
    pub fn new(lang: &str, code: &str, closed: bool) -> Self {
        let mut h = DefaultHasher::new();
        (lang, code).hash(&mut h);
        let starts = std::iter::once(0).chain(code.match_indices('\n').map(|(i, _)| i + 1)).collect();
        Self { lang: highlight::canonical(lang), code: code.into(), hash: h.finish(), closed, starts }
    }

    /// Line `ln` of the block.
    pub fn line(&self, ln: usize) -> &str {
        let Some(&a) = self.starts.get(ln) else { return "" };
        let z = self.starts.get(ln + 1).map_or(self.code.len(), |n| n - 1);
        self.code.get(a..z).unwrap_or_default()
    }

    fn key(&self) -> CodeKey {
        CodeKey { hash: self.hash, lang: self.lang.as_str().into(), code: self.code.clone() }
    }
}

/// A button of a strip.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Btn {
    /// Copy this text («Скопировано» after).
    Copy(String),
    /// Show the block the other way (`key` in the app's toggles).
    Toggle { key: String, label: &'static str, icon: Icon },
    /// Write the preview and open it in the browser.
    Preview { kind: Preview, label: &'static str, code: String },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Head {
    pub key: LineKey,
    pub label: String,
    pub x: f32,
    /// Its width from `x`; 0: to the right edge.
    pub w: f32,
    pub buttons: Vec<Btn>,
}

/// A line of code: a piece of source line `ln` from byte `from`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CodeLine {
    pub t: Text,
    pub src: Arc<Src>,
    pub ln: usize,
    pub from: usize,
    /// The block's left (its plate's), from the answer's left.
    pub left: f32,
}

/// The monospace of code blocks.
pub(super) fn mono(l: &Lay) -> TextStyle {
    TextStyle { size: 12.5, weight: 400, mono: true, italic: false, ..l.env.styles.body }
}

/// Rows of `src` from `x`: its lines wrapped to the plate. Returns the
/// rows' count.
pub(super) fn lines(l: &mut Lay, src: &Arc<Src>, x: f32) -> usize {
    let st = mono(l);
    let max = (l.width - x - 2.0 * INSET).max(40.0);
    let mut join = Join::Para;
    let mut count = 0;
    for (ln, raw) in src.code.split('\n').enumerate() {
        let raw = raw.trim_end_matches('\r');
        // A line too long wraps, its continuations hanging past its indent.
        let fits = l.m.text_width(raw, &st) <= max;
        let lead = raw.len() - raw.trim_start_matches([' ', '\t']).len();
        let hang = if fits { 0.0 } else { (l.m.text_width(&raw[..lead], &st) + l.m.text_width("  ", &st)).min(max / 2.0) };
        let ranges = if fits { std::iter::once(0..raw.len()).collect() } else { nova_paint::wrap::ranges(raw, max - hang, &st, l.m) };
        let wrapped = ranges.len() > 1;
        let mut glue = Join::Glue;
        for (k, std::ops::Range { start: a, end: z }) in ranges.into_iter().enumerate() {
            // A piece that broke at a space ends before it; copied, the
            // space comes back as the join.
            let piece = if wrapped { raw[a..z].trim_end_matches(' ') } else { &raw[a..z] };
            let next = if piece.len() < z - a { Join::Space } else { Join::Glue };
            let text = piece.to_string();
            let w = l.m.text_width(&text, &st);
            let run = Run { start: 0, end: text.len(), style: st, x: 0.0, w, code: false, strike: false, link: None, glyph: None };
            let key = l.key();
            let j = if k > 0 { glue } else { std::mem::replace(&mut join, Join::Break) };
            glue = next;
            let t = Text { text, runs: vec![run], x: x + INSET + if k > 0 { hang } else { 0.0 }, key, join: j, pre: String::new() };
            l.push(LINE * l.env.styles.k, MdRow::Code(CodeLine { t, src: src.clone(), ln, from: a, left: x }));
            count += 1;
        }
    }
    count
}

/// The plate under a block.
pub(super) fn backdrop(b: &mut B, r: RectF) {
    let (top, bottom) = if b.dark { (Color::WHITE.with_alpha(0.065), Color::WHITE.with_alpha(0.045)) } else { (Color::WHITE.with_alpha(0.72), Color::WHITE.with_alpha(0.58)) };
    let style = PlateStyle { ring: b.p.hair_soft, rim: Color::WHITE.with_alpha(if b.dark { 0.06 } else { 0.5 }), ..PlateStyle::fill(12.0, top, bottom) };
    b.plate("md-code-bg", r, style);
}

/// The strip: the language at the left, buttons at the right.
pub(super) fn head(b: &mut B, h: &Head, r: RectF, copied: Option<LineKey>, m: &mut dyn Measure) {
    let x0 = r.x + h.x;
    let end = if h.w > 0.0 { x0 + h.w } else { r.x + r.w };
    let mut right = end - 8.0;
    for btn in h.buttons.iter().rev() {
        let (label, icon, color, action) = match btn {
            Btn::Copy(text) if copied == Some(h.key) => (w::copied(), Icon::Check, b.theme.accent.success, BrainAction::CopyCode(h.key, text.clone())),
            Btn::Copy(text) => (w::copy(), Icon::Copy, b.text2(), BrainAction::CopyCode(h.key, text.clone())),
            Btn::Toggle { key, label, icon } => (*label, *icon, b.text2(), BrainAction::Expand(key.clone())),
            Btn::Preview { kind, label, code } => (*label, Icon::Eye, super::Styles::of(b).link, BrainAction::Preview(*kind, code.clone())),
        };
        let st = b.ts(11.5, 500, color);
        let w = 6.0 + 12.0 + 6.0 + m.text_width(label, &st) + 8.0;
        right -= w;
        let chip = RectF::new(right, r.y + (r.h - 22.0) / 2.0, w, 22.0);
        b.icon(RectF::new(chip.x + 6.0, chip.y + 5.0, 12.0, 12.0), icon, color);
        b.line(chip.x + 24.0, chip.y, chip.h, label, st);
        b.hit(chip, action);
        right -= 4.0;
    }
    if !h.label.is_empty() {
        let st = TextStyle { tracking: 0.04, ..b.mono(11.0, b.text2()) };
        let x = x0 + INSET;
        b.line(x, r.y, r.h, m.ellipsize(&h.label, (right - x - 8.0).max(0.0), &st), st);
    }
    let c = b.text1().with_alpha(if b.dark { 0.07 } else { 0.06 });
    b.plate("md-code-rule", RectF::new(x0, r.y + r.h - 1.0, end - x0, 1.0), PlateStyle::fill(0.0, c, c));
}

/// How a kind of code is drawn: the palette the editor shares.
fn ink(b: &B, kind: Kind) -> Paint {
    let p = highlight::paint(kind);
    let color = match p.ink {
        Ink::Text => b.text1(),
        Ink::Secondary => b.text2(),
        Ink::Punctuation => b.text1().with_alpha(0.72),
        Ink::Success => b.theme.accent.success,
        Ink::Danger => b.theme.accent.danger,
        Ink::Hex { light, dark } => Color::hex(if b.dark { dark } else { light }),
    };
    Paint { color, italic: p.italic, weight: p.weight }
}

/// A colour, slant and weight of a piece.
struct Paint {
    color: Color,
    italic: bool,
    weight: u16,
}

/// A line of code: plain until the block is highlighted, then by kinds.
pub(super) fn line(b: &mut B, c: &CodeLine, r: RectF, m: &mut dyn Measure) {
    let x = r.x + c.t.x;
    let Some(run) = c.t.runs.first() else { return };
    let st = TextStyle { color: b.text1(), ..run.style };
    let src_line = c.src.line(c.ln);
    if c.src.lang == "diff" {
        let tint = match src_line.chars().next() {
            Some('+') if !src_line.starts_with("+++") => Some(b.theme.accent.success),
            Some('-') if !src_line.starts_with("---") => Some(b.theme.accent.danger),
            _ => None,
        };
        if let Some(t) = tint {
            let t = t.with_alpha(if b.dark { 0.16 } else { 0.11 });
            b.plate("md-diff", RectF::new(r.x + c.left + 1.0, r.y, r.w - c.left - 2.0, r.h), PlateStyle::fill(0.0, t, t));
        }
    }
    let ty = r.y + (r.h - st.size * 1.3) / 2.0;
    let colours = if c.src.closed && highlight::known(&c.src.lang) { b.rich.as_deref_mut().and_then(|rich| rich.code.get(&c.src.key())).flatten() } else { None };
    let Some(hl) = colours.as_ref().and_then(|h| h.lines.get(c.ln)) else {
        b.text((x, ty), c.t.text.clone(), st);
        return;
    };
    let (a, z) = (c.from, c.from + c.t.text.len());
    for (k, &(start, kind)) in hl.iter().enumerate() {
        let end = hl.get(k + 1).map_or(src_line.len(), |n| n.0);
        let (p, q) = (start.max(a), end.min(z));
        if p >= q {
            continue;
        }
        let piece = &c.t.text[p - a..q - a];
        if piece.trim().is_empty() {
            continue;
        }
        let Paint { color, italic, weight } = ink(b, kind);
        let dx = m.text_width(&c.t.text[..p - a], &st);
        b.text((x + dx, ty), piece, TextStyle { color, italic, weight, ..st });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_known_by_its_language_and_text() {
        let a = Src::new("rs", "fn main() {}", true);
        assert_eq!(a.lang, "rust");
        assert_eq!(a.hash, Src::new("rs", "fn main() {}", false).hash);
        assert_ne!(a.hash, Src::new("py", "fn main() {}", true).hash);
        assert_ne!(a.hash, Src::new("rs", "fn main() { }", true).hash);
        let lines = Src::new("", "one\n\nthree", true);
        assert_eq!((lines.line(0), lines.line(1), lines.line(2), lines.line(3)), ("one", "", "three", ""));
    }
}
