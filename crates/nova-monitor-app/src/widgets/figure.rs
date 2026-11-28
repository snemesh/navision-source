// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A widget's big reading centred by what shows: the digits big, the unit
//! small and close after them (its top at the digits' top), a word under
//! them, and the group centred on a point by its ink — the digits' height
//! down to the word's baseline — not by line boxes, and across on the
//! digits alone, so «36 %» does not lean left of its ring.

use crate::ui::D;
use nova_anim::RectF;
use nova_app::Measure;
use nova_theme::Color;

/// Where Inter's ink sits in its line box (`size` × 1.3, as `nova_raster`
/// lays a line): digits and capitals from 0.27 of the size down to the
/// baseline at 1.01, lower-case letters from 0.46 (measured).
const CAP_TOP: f32 = 0.27;
const BASE: f32 = 1.01;
const X_TOP: f32 = 0.46;

/// The unit and the word against the digits' size.
const UNIT: f32 = 0.42;
const UNIT_GAP: f32 = 0.05;
const WORD_GAP: f32 = 0.24;
/// How far a comma's tail hangs under the baseline («1,56»): the word
/// keeps clear of it (seen on the sandbox, #690).
const TAIL: f32 = 0.16;
/// The smallest a figure shrinks to fit: read whole rather than cut.
const SHRINK: f32 = 0.6;

/// A big reading: `value` («36») and its `unit` («%», may be empty) in
/// `color`, `word` («процессор», may be empty) under them in `word_color`.
pub struct Figure<'a> {
    pub value: &'a str,
    pub unit: &'a str,
    pub word: &'a str,
    pub size: f32,
    pub weight: u16,
    pub color: Color,
    pub word_size: f32,
    pub word_color: Color,
}

impl<'a> Figure<'a> {
    /// `text` («36 %», «12,3 ГБ», «64°C») split into its value and unit.
    pub fn of(text: &'a str, size: f32, color: Color) -> Self {
        let (value, unit) = split(text);
        Figure { value, unit, word: "", size, weight: 800, color, word_size: 11.0, word_color: color }
    }

    pub fn word(self, word: &'a str, size: f32, color: Color) -> Self {
        Figure { word, word_size: size, word_color: color, ..self }
    }
}

/// `text` split after its last digit: («36», «%») of «36 %», («<1», «%»)
/// of «<1 %», («12,3», «ГБ») of «12,3 ГБ»; all of it a value when it has no
/// digit or nothing after one.
pub fn split(text: &str) -> (&str, &str) {
    let Some((i, c)) = text.char_indices().rev().find(|(_, c)| c.is_ascii_digit()) else { return (text, "") };
    let end = i + c.len_utf8();
    (&text[..end], text[end..].trim_start_matches([' ', '\u{a0}', '\u{2009}', '\u{202f}']))
}

/// `f` centred on (`cx`, `cy`) and kept within `max_w` across (it shrinks
/// down to [`SHRINK`] of its size to fit); the box its ink takes.
pub fn draw(d: &mut D, cx: f32, cy: f32, max_w: f32, f: &Figure, m: &mut dyn Measure) -> RectF {
    let mut size = f.size;
    let mut l = layout(f, size, m);
    // The digits are centred, so the unit after them needs room on its side.
    let half = l.digits / 2.0 + l.unit_gap + l.unit;
    if half * 2.0 > max_w && half > 0.0 {
        size = (size * max_w / (half * 2.0)).max(f.size * SHRINK).floor();
        l = layout(f, size, m);
    }
    let us = (size * UNIT).max(10.0);
    let ws = f.word_size;
    let tail = if f.value.contains([',', ';']) { TAIL * size } else { 0.0 };
    let gap = WORD_GAP * size + tail;
    let ink_h = (BASE - CAP_TOP) * size + if f.word.is_empty() { 0.0 } else { gap + (BASE - X_TOP) * ws };
    let top = cy - ink_h / 2.0;
    let x = cx - l.digits / 2.0;
    d.text((x, top - CAP_TOP * size), f.value, d.ts(size, f.weight, f.color));
    if !f.unit.is_empty() {
        let unit_color = f.color.with_alpha(f.color.a * 0.62);
        d.text((x + l.digits + l.unit_gap, top - CAP_TOP * us), f.unit, d.ts(us, 700, unit_color));
    }
    if !f.word.is_empty() {
        let st = d.ts(ws, 500, f.word_color);
        let w = m.text_width(f.word, &st);
        let base = top + (BASE - CAP_TOP) * size + gap + (BASE - X_TOP) * ws;
        d.text((cx - w / 2.0, base - BASE * ws), f.word, st);
    }
    RectF::new(x, top, l.digits + l.unit_gap + l.unit, ink_h)
}

/// How wide the parts of `f` are at `size`.
struct Widths {
    digits: f32,
    unit_gap: f32,
    unit: f32,
}

fn layout(f: &Figure, size: f32, m: &mut dyn Measure) -> Widths {
    let st = nova_paint::TextStyle { size, weight: f.weight, color: f.color, mono: false, read: 0, tracking: 0.0, italic: false };
    let digits = m.text_width(f.value, &st);
    if f.unit.is_empty() {
        return Widths { digits, unit_gap: 0.0, unit: 0.0 };
    }
    let us = nova_paint::TextStyle { size: (size * UNIT).max(10.0), weight: 700, ..st };
    Widths { digits, unit_gap: size * UNIT_GAP, unit: m.text_width(f.unit, &us) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_splits_after_its_last_digit() {
        assert_eq!(split("36 %"), ("36", "%"));
        assert_eq!(split("<1 %"), ("<1", "%"));
        assert_eq!(split("12,3 ГБ"), ("12,3", "ГБ"));
        assert_eq!(split("64°C"), ("64", "°C"));
        assert_eq!(split("1\u{2009}200"), ("1\u{2009}200", ""));
        assert_eq!(split("—"), ("—", ""));
    }

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.6
        }
    }

    /// A text drawn: what, where its box starts and its size.
    type Drawn = (String, (f32, f32), f32);

    fn drawn(f: &Figure, max_w: f32) -> (RectF, Vec<Drawn>) {
        let theme = nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).expect("the design tokens");
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let (mut plates, mut pixels) = (nova_app::slide::Plates::default(), crate::ui::chart::Pixels::default());
        let marks = crate::ui::Marks { hover: None, pressed: &[], plates: &mut plates, pixels: &mut pixels, scale: 1.0 };
        let mut d = D::new(&mut out, &mut hits, &theme, nova_theme::Mode::Dark, marks, "t");
        let ink = draw(&mut d, 100.0, 100.0, max_w, f, &mut Mono);
        let texts = out
            .into_iter()
            .filter_map(|p| match p {
                nova_app::Prim::Text { pos, text, style } => Some((text, pos, style.size)),
                _ => None,
            })
            .collect();
        (ink, texts)
    }

    #[test]
    fn the_digits_and_the_word_under_them_are_centred_by_their_ink() {
        let f = Figure::of("36 %", 30.0, Color::WHITE).word("процессор", 11.0, Color::WHITE);
        let (ink, texts) = drawn(&f, 400.0);
        let (value, unit, word) = (&texts[0], &texts[1], &texts[2]);
        assert_eq!((value.0.as_str(), unit.0.as_str(), word.0.as_str()), ("36", "%", "процессор"));
        let digits_w = 2.0 * 30.0 * 0.6;
        assert!((value.1 .0 + digits_w / 2.0 - 100.0).abs() < 0.01, "the digits, not the unit with them, are centred: {:?}", value.1);
        assert!(unit.1 .0 > value.1 .0 + digits_w && unit.2 < 15.0, "a small unit right after them: {unit:?}");
        let digit_top = value.1 .1 + CAP_TOP * 30.0;
        let unit_top = unit.1 .1 + CAP_TOP * unit.2;
        assert!((digit_top - unit_top).abs() < 0.01, "the unit's top at the digits' top");
        let word_base = word.1 .1 + BASE * 11.0;
        assert!(((digit_top + word_base) / 2.0 - 100.0).abs() < 0.01, "from the digits' top to the word's baseline, centred");
        assert!((ink.y - digit_top).abs() < 0.01 && (ink.y + ink.h - word_base).abs() < 0.01);
    }

    #[test]
    fn the_word_keeps_clear_of_a_comma_tail() {
        let gap = |text: &str| {
            let (_, t) = drawn(&Figure::of(text, 30.0, Color::WHITE).word("свободно", 11.0, Color::WHITE), 400.0);
            let digits_base = t[0].1 .1 + BASE * 30.0;
            let word_top = t[2].1 .1 + X_TOP * 11.0;
            word_top - digits_base
        };
        let (plain, comma) = (gap("156 ГБ"), gap("1,56 ТБ"));
        assert!(comma >= plain + TAIL * 30.0 - 0.01, "{plain} {comma}");
        assert!(comma > TAIL * 30.0 + 4.0, "the comma's tail and a gap under it: {comma}");
    }

    #[test]
    fn a_figure_shrinks_to_fit_but_no_further_than_it_reads() {
        let f = Figure::of("1047 Вт", 40.0, Color::WHITE);
        let (ink, texts) = drawn(&f, 80.0);
        assert!(texts[0].2 < 40.0 && texts[0].2 >= 24.0, "{:?}", texts[0]);
        assert!(ink.w <= 80.0 || texts[0].2 == 24.0);
        let (_, alone) = drawn(&Figure::of("64", 28.0, Color::WHITE), 400.0);
        assert_eq!(alone.len(), 1, "no unit, no word: the digits alone");
        assert!((alone[0].1 .1 + CAP_TOP * 28.0 + (BASE - CAP_TOP) * 28.0 / 2.0 - 100.0).abs() < 0.01, "centred by their own ink");
    }
}
